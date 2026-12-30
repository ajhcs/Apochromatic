"""Shared driver: private X display, viewer process, synthetic PDF and observable waits.

Outcomes are kept apart on purpose:
  AppDefect     the app did something observable that contradicts the expectation
  HarnessError  the runner could not set up, drive or observe the app
  Unsupported   the feature or environment under test is not present
Anything else that escapes a case is reported as a harness error.
"""
import ctypes as c
import hashlib
import os
import re
import shutil
import subprocess as sp
import sys
import tempfile
import time
import tomllib
from contextlib import contextmanager
from pathlib import Path

import numpy as np
import pymupdf
from PIL import Image, ImageGrab
from scipy import ndimage

SIZE = (1060, 760)
PAGES = 12
APP_CLASS = 'io.github.ajhcs.Apochromatic'
CARD = (304, 156)          # comment card, in window pixels at scale 1
IRIS = (88, 86, 214)       # nominal outline colour; detection is by blueness, not equality


class AppDefect(AssertionError):
    pass


class HarnessError(RuntimeError):
    pass


class Unsupported(RuntimeError):
    pass


def check(condition, message):
    """An expectation of the app. A false condition is an app defect."""
    if not condition:
        raise AppDefect(message)


def wait_for(probe, what, timeout=8.0, step=0.04, error=AppDefect, detail=None):
    """Poll until probe() is truthy and return its value."""
    end = time.monotonic() + timeout
    while True:
        value = probe()
        if value:
            return value
        if time.monotonic() >= end:
            extra = f' ({detail()})' if detail else ''
            raise error(f'Timed out after {timeout:g}s waiting for {what}{extra}')
        time.sleep(step)


def sha256(path):
    with open(path, 'rb') as f:
        return hashlib.file_digest(f, 'sha256').hexdigest()


# ---------------------------------------------------------------- documents

def sentence(page):
    """The only text on one-based page `page`."""
    return f'Chapter {page:02d} contains specimen number {1000 + page} for review.'


def make_pdf(path, pages=PAGES):
    with pymupdf.open() as doc:
        for i in range(1, pages + 1):
            doc.new_page(width=612, height=792).insert_text((72, 135), sentence(i), fontsize=17)
        doc.save(path)
    return path


# ---------------------------------------------------------------- X display

class Display:
    """XTest input and a clipboard on the display named by $DISPLAY."""

    def __init__(self):
        if os.environ.get('APOCHECK_PRIVATE_DISPLAY') != '1':
            raise HarnessError('Refusing to run outside the private display made by run.sh')
        x, t = c.CDLL('libX11.so.6'), c.CDLL('libXtst.so.6')
        P, U, I = c.c_void_p, c.c_ulong, c.c_int
        x.XOpenDisplay.restype = P
        x.XSetInputFocus.argtypes = [P, U, I, U]
        x.XWarpPointer.argtypes = [P, U, U, I, I, I, I, I, I]
        x.XKeysymToKeycode.argtypes = [P, U]
        x.XStringToKeysym.argtypes = [c.c_char_p]
        x.XStringToKeysym.restype = U
        x.XSync.argtypes = [P, I]
        t.XTestFakeButtonEvent.argtypes = t.XTestFakeKeyEvent.argtypes = [P, I, I, U]
        self.x, self.t = x, t
        self.d = x.XOpenDisplay(None)
        if not self.d:
            raise HarnessError('Cannot open the private X display')
        import tkinter
        self.tk = tkinter.Tk()
        self.tk.withdraw()
        self.tk.update()

    def flush(self, pause=0.0):
        self.x.XSync(self.d, 0)
        time.sleep(pause)

    def code(self, name):
        code = self.x.XKeysymToKeycode(self.d, self.x.XStringToKeysym(name.encode()))
        if not code:
            raise HarnessError(f'No keycode for {name}')
        return code

    def key(self, *names, pause=0.03):
        """Press a chord such as key('Control_L', 'z')."""
        codes = [self.code(n) for n in names]
        # A chord with no time between its transitions leaves the toolkit
        # with a stale modifier state, and the next click is ignored.
        gap = 0.02 if len(codes) > 1 else 0.004
        for code in codes:
            self.t.XTestFakeKeyEvent(self.d, code, 1, 0)
            self.flush(gap)
        for code in reversed(codes):
            self.t.XTestFakeKeyEvent(self.d, code, 0, 0)
            self.flush(gap)
        time.sleep(pause)

    def button(self, down):
        self.t.XTestFakeButtonEvent(self.d, 1, int(down), 0)
        self.flush(0.035)

    # The clipboard belongs to this Xvfb, so nothing reaches the user's.
    def clipboard_reset(self):
        self.sentinel = f'apocheck-{time.monotonic_ns()}'
        self.tk.clipboard_clear()
        self.tk.clipboard_append(self.sentinel)
        self.tk.update()

    def clipboard(self):
        """Clipboard text, or None while it still holds our sentinel."""
        import tkinter
        self.tk.update()
        try:
            text = self.tk.clipboard_get(type='UTF8_STRING')
        except tkinter.TclError:
            return None
        return None if text == self.sentinel else text


# ---------------------------------------------------------------- images

def pixels(image):
    return np.asarray(image.convert('RGB')).astype(np.int16)


def find_cards(image):
    """Boxes (x0, y0, x1, y1) of open 304x156 comment cards.

    A card is white on a white page, so it is found by its soft shadow: a
    connected neutral near-white halo of about the card's size.
    """
    a = pixels(image)
    spread = a.max(2) - a.min(2)
    level = a.min(2)
    halo = (spread <= 6) & (level < 254) & (level > 200)
    halo[:44] = False
    found = []
    labels, _ = ndimage.label(halo, structure=np.ones((3, 3)))
    for box in ndimage.find_objects(labels):
        ys, xs = box
        w, h = xs.stop - xs.start, ys.stop - ys.start
        if not (CARD[0] <= w <= CARD[0] + 60 and CARD[1] <= h <= CARD[1] + 60):
            continue
        # The halo is symmetric in x and falls downwards in y (11 above, 17 below).
        x = xs.start + round((w - CARD[0]) / 2)
        y = ys.start + round((h - CARD[1]) * 0.4)
        found.append((x, y, x + CARD[0], y + CARD[1]))
    return found


# ---------------------------------------------------------------- viewer

class Viewer:
    """One window of the binary on one document and profile."""

    def __init__(self, display, binary, path, profile, renderer, log, evidence, lang='en', extra=None, password=None):
        self.extra, self.password = extra or {}, password
        self.x, self.binary, self.path = display, Path(binary), Path(path)
        self.profile, self.requested, self.log_path = Path(profile), renderer, Path(log)
        self.evidence, self.lang = Path(evidence), lang
        self.app = self.wid = None

    # -- process
    def start(self):
        env = {k: v for k, v in os.environ.items()
               if not k.startswith(('APOCHROMATIC_', 'WAYLAND_', 'DBUS_', 'XDG_', 'MALLOC_'))
               and k not in ('LD_PRELOAD', 'ICED_BACKEND', 'XAUTHLOCALHOSTNAME')}
        for k in ('CONFIG_HOME', 'RUNTIME_DIR', 'STATE_HOME', 'DATA_HOME', 'CACHE_HOME'):
            env['XDG_' + k] = str(self.profile)
        env.update(HOME=str(self.profile), ICED_BACKEND={'cpu': 'tiny-skia', 'wgpu': 'wgpu'}[self.requested],
                   APOCHROMATIC_LANG=self.lang, APOCHROMATIC_STARTUP=str(time.time_ns() // 1000), **self.extra)
        self.log_file = open(self.log_path, 'xb')
        # The enclosing scratch and profile remain private. Use a common user
        # umask inside them so run.sh's 077 cannot hide a permissive review.
        self.app = sp.Popen([self.binary, '--', self.path], env=env, stdin=sp.DEVNULL,
                            stdout=self.log_file, stderr=self.log_file, umask=0o022)
        self.wid = wait_for(self._window, 'the app window', 20, error=HarnessError, detail=self._tail)
        if self.password:
            wait_for(self._viewable, 'the window to be mapped', 10, error=HarnessError)
            self.x.x.XSetInputFocus(self.x.d, self.wid, 2, 0)
            time.sleep(.5)
            self.settle(timeout=15)
            self.click(SIZE[0] // 2, 420)
            self.type(self.password)
            self.key('Return')
        wait_for(lambda: 'pages whole' in self.log(), 'the first pages in the startup trace',
                 20, error=HarnessError, detail=self._tail)
        wait_for(self._viewable, 'the window to be mapped', 10, error=HarnessError)
        self.x.x.XSetInputFocus(self.x.d, self.wid, 2, 0)
        self.move(SIZE[0] // 2, SIZE[1] // 2)
        self.settle(timeout=15)
        self.renderer = self.detect_renderer()
        return self

    def _tail(self):
        return f'exit={self.app.poll()}'

    def _window(self):
        if self.app.poll() is not None:
            raise HarnessError(f'The binary exited with {self.app.returncode} before showing a window')
        tree = sp.run(['xwininfo', '-root', '-tree'], text=True, capture_output=True).stdout
        for row in tree.splitlines():
            if APP_CLASS in row:
                m = re.search(r'(\d+)x(\d+)[+-]\d+[+-]\d+\s+\+(-?\d+)\+(-?\d+)', row)
                w, h, x, y = map(int, m.groups())
                wid = int(row.split()[0], 16)
                pid = sp.run(['xprop', '-id', hex(wid), '_NET_WM_PID'], text=True, capture_output=True).stdout
                if pid.split()[-1:] != [str(self.app.pid)] or (w, h) != SIZE:
                    continue
                self.box = (x, y, x + w, y + h)
                return wid

    def _viewable(self):
        info = sp.run(['xwininfo', '-id', hex(self.wid)], text=True, capture_output=True).stdout
        return 'IsViewable' in info

    def log(self):
        return self.log_path.read_text(errors='replace')

    def detect_renderer(self):
        """What is really drawing, from the trace and the loaded libraries."""
        maps = Path(f'/proc/{self.app.pid}/maps').read_text()
        adapter = re.search(r'adapter found: (.+)', self.log())
        vulkan = 'libvulkan_' in maps
        if adapter or vulkan:
            name = adapter[1].strip() if adapter else 'unknown adapter'
            software = 'llvmpipe' in name.lower() or 'libvulkan_lvp' in maps
            kind = 'wgpu'
        else:
            name, software, kind = 'tiny-skia', True, 'cpu'
        found = dict(requested=self.requested, detected=kind, adapter=name, software=software)
        if kind != self.requested:
            raise HarnessError(f'Asked for {self.requested} but the app draws with {found}')
        return found

    def running(self):
        return self.app.poll() is None

    def wait_exit(self, timeout=10):
        try:
            code = self.app.wait(timeout)
        except sp.TimeoutExpired:
            raise AppDefect(f'The app was still running {timeout}s after being closed') from None
        check(code == 0, f'The app exited with status {code}')
        self.check_log()

    def check_log(self):
        for line in self.log().splitlines():
            if 'panicked' in line or 'ERROR' in line or 'without single instance' in line:
                raise AppDefect('The app logged: ' + line[:300])

    def close(self, *chord):
        """Close with a shortcut (default Ctrl+Q) and require a clean exit."""
        self.key(*(chord or ('Control_L', 'q')))
        self.wait_exit()

    def kill(self):
        if self.app and self.app.poll() is None:
            self.app.terminate()
            try:
                self.app.wait(4)
            except sp.TimeoutExpired:
                self.app.kill()
                self.app.wait()
        if self.app:
            self.log_file.close()

    # -- input, in window coordinates
    def key(self, *names, pause=0.03):
        self.x.key(*names, pause=pause)

    def move(self, x, y):
        self.x.x.XWarpPointer(self.x.d, 0, self.wid, 0, 0, 0, 0, int(x), int(y))
        self.x.flush(0.04)

    def click(self, x, y, count=1):
        self.move(x, y)
        for _ in range(count):
            self.x.button(True)
            self.x.button(False)

    def drag(self, x, y, u, v, steps=8):
        self.move(x, y)
        self.x.button(True)
        for i in range(1, steps + 1):
            self.move(round(x + (u - x) * i / steps), round(y + (v - y) * i / steps))
        self.x.button(False)

    def type(self, text):
        for ch in text:
            if ch == ' ':
                self.key('space', pause=0.02)
            elif ch.isascii() and (ch.islower() or ch.isdigit()):
                self.key(ch, pause=0.02)
            else:
                raise HarnessError(f'type() takes lower-case ASCII, digits and spaces, not {ch!r}')

    # -- screen
    def grab(self):
        return ImageGrab.grab(bbox=self.box, xdisplay=os.environ['DISPLAY']).convert('RGB')

    def snap(self, label):
        image = self.grab()
        image.save(self.evidence / f'{label}.png')
        return image

    def settle(self, timeout=6, still=0.25):
        """Wait until the window stops changing (a blinking caret is ignored)."""
        end = time.monotonic() + timeout
        last, since = pixels(self.grab()), time.monotonic()
        while time.monotonic() - since < still:
            if time.monotonic() > end:
                raise HarnessError(f'The window kept changing for {timeout}s')
            time.sleep(0.05)
            now = pixels(self.grab())
            ys, xs = np.nonzero(np.abs(now - last).max(2) > 8)
            caret = len(xs) and np.ptp(xs) <= 3 and np.ptp(ys) <= 30
            if len(xs) and not caret:
                since = time.monotonic()
            last = now
        return self.grab()

    # -- comment card
    def card(self, timeout=6):
        """Wait for a comment card and return its box (x0, y0, x1, y1)."""
        def one():
            cards = find_cards(self.grab())
            return cards[0] if len(cards) == 1 else None
        box = wait_for(one, 'one comment card on screen', timeout, detail=lambda:
                       'check the failure screenshot: a card over the page edge is not detected')
        self.settle()
        return box

    def no_card(self, timeout=6):
        wait_for(lambda: not find_cards(self.grab()), 'the comment card to close', timeout)

    def choose(self, destination):
        """Pick a destination in the first-use card: 'local' or 'pdf'."""
        x, y, _, _ = self.card()
        self.click(x + 150, y + {'local': 66, 'pdf': 118}[destination])
        self.settle()
        return self.card()

    def save(self):
        self.key('Control_L', 'Return')

    def click_save(self):
        _, _, u, v = self.card()
        self.click(u - 36, v - 23)

    def click_delete(self):
        """Press the bin in an already saved comment's card."""
        x, _, _, v = self.card()
        self.click(x + 28, v - 24)

    def comment_tool(self):
        before = pixels(self.grab())
        self.key('Control_L', 'Alt_L', 'm')

        def reacted():
            return (np.abs(pixels(self.grab()) - before).max(2) > 8).sum() > 500
        wait_for(reacted, 'any reaction to the Comment shortcut, Ctrl+Alt+M', 5, error=Unsupported)
        self.settle()

    def undo(self):
        self.key('Control_L', 'z')

    def redo(self):
        self.key('Control_L', 'Shift_L', 'z')

    def copy_marks(self, timeout=8):
        """Use Copy marks and return the new clipboard text."""
        self.x.clipboard_reset()
        self.key('Control_L', 'Shift_L', 'm')
        return wait_for(self.x.clipboard, 'Copy marks to fill the clipboard', timeout)


# ---------------------------------------------------------------- case context

class Case:
    """Scratch, profile and evidence for one case. The PDF and profile persist across windows."""

    def __init__(self, display, binary, renderer, scratch, evidence):
        self.x, self.binary, self.renderer = display, Path(binary), renderer
        self.evidence = Path(evidence)
        self.evidence.mkdir(parents=True)
        self.scratch = Path(scratch)
        self.profile = self.scratch / 'p'
        self.profile.mkdir(mode=0o700)
        self.pdf = make_pdf(self.scratch / 'Review.pdf')
        self.original = sha256(self.pdf)
        self.windows = 0
        self.detected = []
        self.notes = {}        # extra machine-readable facts for the result
        self.env = {}          # extra environment for the app, such as slowdisk

    @contextmanager
    def view(self, path=None, lang='en', password=None):
        """Open a window. Leaving the block closes it cleanly unless it already exited."""
        self.windows += 1
        v = Viewer(self.x, self.binary, path or self.pdf, self.profile, self.renderer,
                   self.evidence / f'window-{self.windows}.log', self.evidence, lang, self.env, password)
        try:
            v.start()
            self.detected.append(v.renderer)
            yield v
            if v.running():
                v.close()
        except BaseException:
            if v.wid and v.running():
                try:
                    v.snap(f'failure-window-{self.windows}')
                except Exception as e:
                    print('No failure screenshot:', e, file=sys.stderr)
            raise
        finally:
            v.kill()

    # -- the separate local comments
    def review_files(self):
        return sorted(self.profile.glob('**/reviews/*.toml'))

    def review(self):
        """Parsed local review, or None if there is none."""
        files = self.review_files()
        if not files:
            return None
        check(len(files) == 1, f'{len(files)} review files for one PDF')
        try:
            return tomllib.loads(files[0].read_text())
        except FileNotFoundError:      # replaced or removed as we looked
            return None

    def comments(self):
        return (self.review() or {}).get('comment', [])

    def wait_comments(self, *contents, timeout=8):
        """Wait until the local comments have exactly these texts, in any order."""
        want = sorted(contents)
        wait_for(lambda: sorted(m['contents'] for m in self.comments()) == want,
                 f'local comments {want[:2]}{"..." if len(want) > 2 else ""} ({len(want)})', timeout,
                 detail=lambda: f'have {[m["contents"] for m in self.comments()][:3]}')
        return self.comments()

    def unchanged(self):
        check(sha256(self.pdf) == self.original, 'The PDF bytes changed')

    # -- the PDF, through a reader other than the app
    def annotations(self, path=None):
        """[[(type, contents), ...] per page] as MuPDF reads them, or None mid-write."""
        try:
            with pymupdf.open(path or self.pdf) as doc:
                return [[(a.type[1], a.info['content']) for a in page.annots()] for page in doc]
        except (pymupdf.FileDataError, pymupdf.EmptyFileError, FileNotFoundError):
            return None

    def wait_annotations(self, predicate, what, timeout=10):
        def probe():
            rows = self.annotations()
            return rows if rows is not None and predicate(rows) else None
        return wait_for(probe, what, timeout, detail=lambda: f'have {str(self.annotations())[:300]}')

    def keep(self):
        """Preserve the generated PDF and local review beside the screenshots."""
        if self.pdf.exists():          # a case may delete it
            shutil.copyfile(self.pdf, self.evidence / 'Review.pdf')
        for i, f in enumerate(self.review_files()):
            shutil.copyfile(f, self.evidence / f'review-{i}.toml')


@contextmanager
def scratch_dir(root=None):
    # Short names: the app's instance socket path must stay under 108 bytes.
    with tempfile.TemporaryDirectory(prefix='q', dir=root) as d:
        if len(os.fsencode(d)) + len('/p/Apochromatic-dev/instance.sock') > 107:
            raise HarnessError(f'Scratch path is too long for the app socket: {d}')
        yield Path(d)
