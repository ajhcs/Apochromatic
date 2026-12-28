"""Find drawn comment outlines and pins in screenshots, and compare them. Pure image code.

Convention. Window pixel i covers [i, i + 1), and the pointer at pixel p is at
coordinate p. The app strokes an area centred on its path, so each side is
reported as the coordinate of the stroke's centre line: the coverage-weighted
mean of the pixel centres i + 0.5 across it. A box dragged from 395 to 525
therefore measures about 395 and 525 whatever the stroke width.

Coverage comes from the stroke's chroma, B - (R + G) / 2, which is zero for
paper, black text, grey shadows and their antialiasing, and so is linear in the
coverage of the stroke over any of them.
"""
import numpy as np
from scipy import ndimage

STROKE = (86, 79, 218)     # as drawn, opaque
NEAR = 26                  # per-channel distance that still counts as solid stroke
CHROMA = STROKE[2] - (STROKE[0] + STROKE[1]) / 2
TOOLBAR = 44               # rows of window chrome above the document
MIN_SIDE = 12
REACH = 4                  # half-width of the band searched across a side
TOLERANCE = 1.0            # pixels, for antialiasing
QUANTUM = 0.05             # 8-bit colour rounding in a measured centre line


class OutlineError(ValueError):
    """No measurement could be made. `reason` is absent, partial or several."""

    def __init__(self, reason, message):
        super().__init__(f'{reason}: {message}')
        self.reason = reason


def _array(image):
    return np.asarray(image.convert('RGB') if hasattr(image, 'convert') else image)[..., :3].astype(np.int16)


def _solid(a):
    mask = np.abs(a - np.array(STROKE)).max(2) <= NEAR
    mask[:TOOLBAR] = False
    return mask


def _coverage(a):
    return np.clip((a[..., 2] - (a[..., 0] + a[..., 1]) / 2) / CHROMA, 0, 1)


def _gap(line):
    """Longest run of False in a 1-D mask."""
    best = run = 0
    for hit in line:
        run = 0 if hit else run + 1
        best = max(best, run)
    return best


def _side(cover, at, lo, hi, vertical):
    """Centre line and thickness of the side near pixel `at`, between lo and hi along it."""
    start = max(0, at - REACH)
    band = cover[lo:hi, start:at + REACH + 1] if vertical else cover[start:at + REACH + 1, lo:hi].T
    profile = np.median(band, axis=0)
    # Either side of the stroke may be tinted by a highlight. Count only what
    # the stroke adds over the background at that end of the band.
    peak = int(profile.argmax())
    for part in (slice(None, peak), slice(peak + 1, None)):
        if len(profile[part]):
            behind = profile[0 if part.stop == peak else -1]
            profile[part] = (profile[part] - behind) / max(1 - behind, 0.05)
    profile[profile < 0.03] = 0
    return float((profile * (start + np.arange(len(profile)) + 0.5)).sum() / profile.sum()), float(profile.sum())


def _measure(a, solid, box):
    """The outline whose solid pixels fill `box`, or the reason it is not one."""
    ys, xs = box
    h, w = ys.stop - ys.start, xs.stop - xs.start
    if w < MIN_SIDE or h < MIN_SIDE:
        return 'only a fragment', None
    part = solid[ys, xs]
    # Solid stroke must be on every line across each side, corners included.
    sides = dict(left=part[:, :REACH].any(1), right=part[:, -REACH:].any(1),
                 top=part[:REACH].any(0), bottom=part[-REACH:].any(0))
    broken = {name: _gap(line) for name, line in sides.items() if _gap(line) > 1}
    if broken:
        return f'gaps in pixels: {broken}', None
    if part[REACH:-REACH, REACH:-REACH].mean() > 0.05:
        return 'filled, not an outline', None
    cover = _coverage(a)
    y0, y1, x0, x1 = ys.start + REACH, ys.stop - REACH, xs.start + REACH, xs.stop - REACH
    found = [_side(cover, xs.start, y0, y1, True), _side(cover, ys.start, x0, x1, False),
             _side(cover, xs.stop - 1, y0, y1, True), _side(cover, ys.stop - 1, x0, x1, False)]
    if max(t for _, t in found) > REACH:
        return 'a side is too thick to be the stroke', None
    return None, dict(box=[round(c, 2) for c, _ in found], stroke=[round(t, 2) for _, t in found],
                      ink=[xs.start, ys.start, xs.stop, ys.stop])


def find_outline(image):
    """Measure the single area outline: box (left, top, right, bottom centre lines),
    stroke (thickness per side) and ink (bounds of the solid pixels). Raises OutlineError."""
    a = _array(image)
    solid = _solid(a)
    labels, _ = ndimage.label(solid, structure=np.ones((3, 3)))
    found, rejected = [], []
    for box in ndimage.find_objects(labels):
        ys, xs = box
        if max(ys.stop - ys.start, xs.stop - xs.start) < MIN_SIDE:
            continue
        reason, outline = _measure(a, solid, box)
        if outline:
            found.append(outline)
        else:
            rejected.append(f'x {xs.start}-{xs.stop} y {ys.start}-{ys.stop} {reason}')
    if len(found) == 1:
        return found[0]
    if found:
        raise OutlineError('several', f'{len(found)} outlines at {[f["box"] for f in found]}')
    if rejected:
        raise OutlineError('partial', '; '.join(rejected[:4]))
    raise OutlineError('absent', 'no stroke-coloured shape')


def find_pin(image):
    """Measure the single saved or draft pin. It is a filled square bubble whose
    lower-left corner is the point it marks. That corner is a thin tip which
    antialiasing eats, so it is derived from the straight left, top and right edges."""
    a = _array(image)
    solid = _solid(a)
    labels, _ = ndimage.label(solid, structure=np.ones((3, 3)))
    cover = _coverage(a)
    found, rejected = [], []
    for ys, xs in ndimage.find_objects(labels):
        w, h = xs.stop - xs.start, ys.stop - ys.start
        if max(w, h) < MIN_SIDE:
            continue
        where = f'x {xs.start}-{xs.stop} y {ys.start}-{ys.stop}'
        if min(w, h) < MIN_SIDE or not 0.8 <= h / w <= 1.2 or solid[ys, xs].mean() < 0.5:
            rejected.append(f'{where} is not a whole bubble')
            continue
        # The left and right edges are straight from 24% to 57% down, the top from 24% to 76% across.
        rows = slice(ys.start + round(h * 0.28), ys.start + round(h * 0.32) + 1)
        cols = slice(xs.start + round(w * 0.35), xs.start + round(w * 0.65))
        # An edge is the first solid pixel less the coverage of the pixels just outside it.
        left = xs.start - float(np.median(cover[rows, max(0, xs.start - 2):xs.start], axis=0).sum())
        right = xs.stop + float(np.median(cover[rows, xs.stop:xs.stop + 2], axis=0).sum())
        top = ys.start - float(np.median(cover[max(0, ys.start - 2):ys.start, cols], axis=1).sum())
        side = right - left
        if abs(top + side - ys.stop) > 3:
            rejected.append(f'{where} has no tip where its lower-left corner should be')
            continue
        found.append(dict(tip=[round(left, 2), round(top + side, 2)], side=round(side, 2),
                          ink=[xs.start, ys.start, xs.stop, ys.stop]))
    if len(found) == 1:
        return found[0]
    if found:
        raise OutlineError('several', f'{len(found)} pins at {[f["tip"] for f in found]}')
    if rejected:
        raise OutlineError('partial', '; '.join(rejected[:4]))
    raise OutlineError('absent', 'no pin-coloured shape')


def find_tint(image):
    """Bounds of the single pale highlight of a text comment, in whole pixels."""
    a = _array(image)
    chroma = a[..., 2] - (a[..., 0] + a[..., 1]) / 2
    pale = (chroma > 15) & (chroma < 80) & (a[..., 2] > 240)
    pale[:TOOLBAR] = False
    # Close over the letters, which carry less tint than the paper between them.
    labels, _ = ndimage.label(ndimage.binary_closing(pale, np.ones((9, 9))))
    found = [[x.start, y.start, x.stop, y.stop] for y, x in ndimage.find_objects(labels)
             if x.stop - x.start >= MIN_SIDE and y.stop - y.start >= MIN_SIDE]
    if len(found) != 1:
        raise OutlineError('several' if found else 'absent', f'{len(found)} tinted areas {found[:4]}')
    return dict(box=found[0])


def compare(measured, expected, tolerance=TOLERANCE):
    """Compare two boxes or points edge by edge. ok when every edge is within tolerance."""
    if len(measured) != len(expected):
        raise ValueError('Cannot compare a box with a point')
    offsets = [round(float(m) - float(e), 2) for m, e in zip(measured, expected)]
    return dict(ok=max(map(abs, offsets)) <= tolerance + QUANTUM, offsets=offsets)


# ------------------------------------------------ where page points are on screen

def find_text(image, bottom=690):
    """Ink bounds of the first line of black page text, clear of the toolbar and the help bar."""
    a = _array(image)[:bottom]
    dark = a.max(2) < 110
    dark[:TOOLBAR] = False
    rows = np.nonzero(dark.any(1))[0]
    if not len(rows):
        raise OutlineError('absent', 'no page text on screen')
    end = next((i for i in range(len(rows) - 1) if rows[i + 1] - rows[i] > 12), len(rows) - 1)
    y0, y1 = int(rows[0]), int(rows[end]) + 1
    cols = np.nonzero(dark[y0:y1].any(0))[0]
    return [int(cols[0]), y0, int(cols[-1]) + 1, y1]


def find_page(image, points_wide):
    """(x, y, scale) of a page from its white sheet, which must show its top and both sides."""
    white = _array(image).min(2) >= 252
    # Text or a card breaks the run on some rows, so take the longest one.
    best = (0, 0, 0)
    for y in range(TOOLBAR + 20, white.shape[0] - 60, 10):
        edges = np.flatnonzero(np.diff(np.r_[0, white[y].astype(np.int8), 0]))
        for lo, hi in zip(edges[::2], edges[1::2]):
            best = max(best, (int(hi - lo), int(lo), y))
    width, left, y = best
    if width < white.shape[1] // 2:
        raise OutlineError('absent', 'no full-width page on screen')
    col = left + 20
    top = y
    while top > TOOLBAR and white[top - 1, col]:
        top -= 1
    if top == TOOLBAR:
        raise OutlineError('partial', 'the top of the page is off screen')
    return left, top, width / points_wide


def to_screen(rect, page):
    x, y, scale = page
    return [round(v * scale + (y if i % 2 else x), 2) for i, v in enumerate(rect)]


def follow(page, before, after):
    """`page` after scrolling or zooming, from the same line of text in both views."""
    x, y, scale = page
    ratio = (after[2] - after[0]) / (before[2] - before[0])
    return after[0] - (before[0] - x) * ratio, after[1] - (before[1] - y) * ratio, scale * ratio


# ------------------------------------------------ across renderers

def compare_renderers(rows):
    """Compare CPU with WGPU for each measured stage in result.json's `cases`.

    Returns [{case, stage, cpu, wgpu, offsets, ok}]. ok is None when one side
    has no measurement. Agreement only: both can be wrong in the same way, and
    each renderer's own case judges that.
    """
    found = {}
    for row in rows:
        for stage, box in ((row.get('facts') or {}).get('boxes') or {}).items():
            found.setdefault((row['case'], stage), {})[row['renderer']] = box
    result = []
    for (case, stage), boxes in found.items():
        cpu, wgpu = boxes.get('cpu'), boxes.get('wgpu')
        verdict = compare(wgpu, cpu) if cpu and wgpu else dict(ok=None, offsets=None)
        result.append(dict(case=case, stage=stage, cpu=cpu, wgpu=wgpu, **verdict))
    return result
