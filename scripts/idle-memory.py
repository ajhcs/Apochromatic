#!/usr/bin/env python3
"""Measures what the app holds while it does nothing (Windows 11).

    python scripts/idle-memory.py [--runs N] [--idle S] [--file F] [--map] EXE...
    python scripts/idle-memory.py --steps FILE... -- EXE...

Every run is hidden: no window shows, and settings, caches and the instance
pipe are the run's own (see `hidden_run` in apochromatic-store). The number
that counts is the private working set, which Task Manager lists as Memory.

The builds take turns. The first round fills the caches and is not counted.
With --map the largest pieces of the last run are listed too.

With --steps one run opens the files one after another, each followed by a
start window and the end of the document's window, and lists what is held at
every step: what a closed document leaves behind.
"""
import argparse
import collections
import ctypes
import os
import statistics
import subprocess
import tempfile
import time
from ctypes import wintypes

MB = 2**20
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
user32 = ctypes.WinDLL("user32")
psapi = ctypes.WinDLL("psapi")
user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))


class Counters(ctypes.Structure):
    """PROCESS_MEMORY_COUNTERS_EX2"""

    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
        (name, ctypes.c_size_t)
        for name in (
            "peak", "working", "a", "b", "c", "d", "pagefile", "peak_pagefile",
            "commit", "private_working", "shared_commit",
        )
    ]


class Region(ctypes.Structure):
    """MEMORY_BASIC_INFORMATION"""

    _fields_ = [
        ("base", ctypes.c_size_t), ("allocation", ctypes.c_size_t),
        ("first_protect", wintypes.DWORD), ("partition", wintypes.DWORD),
        ("size", ctypes.c_size_t), ("state", wintypes.DWORD),
        ("protect", wintypes.DWORD), ("type", wintypes.DWORD), ("pad", wintypes.DWORD),
    ]


kernel32.K32GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
kernel32.VirtualQueryEx.argtypes = [
    wintypes.HANDLE, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t,
]
kernel32.VirtualQueryEx.restype = ctypes.c_size_t
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
psapi.QueryWorkingSetEx.argtypes = [wintypes.HANDLE, ctypes.c_void_p, wintypes.DWORD]
psapi.GetMappedFileNameW.argtypes = [
    wintypes.HANDLE, ctypes.c_size_t, wintypes.LPWSTR, wintypes.DWORD,
]


def counters(handle):
    found = Counters(cb=ctypes.sizeof(Counters))
    if not kernel32.K32GetProcessMemoryInfo(handle, ctypes.byref(found), found.cb):
        raise ctypes.WinError(ctypes.get_last_error())
    return found


def windows(pid):
    """The sizes of the process's windows, in pixels."""
    sizes = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(window, _):
        owner, area = wintypes.DWORD(), wintypes.RECT()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid:
            user32.GetClientRect(window, ctypes.byref(area))
            if area.right > 200:
                sizes.append(f"{area.right}x{area.bottom}")
        return True

    user32.EnumWindows(each, 0)
    return sizes


def app_windows(pid):
    """The handles of the process's own windows, not of Windows' helpers."""
    found = set()

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def each(window, _):
        owner, area = wintypes.DWORD(), wintypes.RECT()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == pid:
            user32.GetClientRect(window, ctypes.byref(area))
            if area.right > 200:
                found.add(window)
        return True

    user32.EnumWindows(each, 0)
    return found


def threads(pid):
    """How many threads the process has."""

    class Entry(ctypes.Structure):
        _fields_ = [
            (name, wintypes.DWORD)
            for name in ("size", "usage", "thread", "owner", "base", "delta", "flags")
        ]

    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = wintypes.HANDLE(kernel32.CreateToolhelp32Snapshot(4, 0))
    entry, count = Entry(size=ctypes.sizeof(Entry)), 0
    more = kernel32.Thread32First(snapshot, ctypes.byref(entry))
    while more:
        count += entry.owner == pid
        more = kernel32.Thread32Next(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return count


def started_by(pid):
    """The processes that this one started and that still run."""

    class Entry(ctypes.Structure):
        _fields_ = [
            ("size", wintypes.DWORD), ("usage", wintypes.DWORD), ("process", wintypes.DWORD),
            ("heap", ctypes.c_size_t), ("module", wintypes.DWORD), ("threads", wintypes.DWORD),
            ("parent", wintypes.DWORD), ("priority", wintypes.LONG), ("flags", wintypes.DWORD),
            ("name", wintypes.WCHAR * 260),
        ]

    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = wintypes.HANDLE(kernel32.CreateToolhelp32Snapshot(2, 0))
    entry, found = Entry(size=ctypes.sizeof(Entry)), []
    more = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
    while more:
        if entry.parent == pid:
            found.append(entry.process)
        more = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return found


def opened(pid):
    """A handle to measure the process with, and to end it."""
    # PROCESS_QUERY_INFORMATION, PROCESS_VM_READ and PROCESS_TERMINATE
    handle = kernel32.OpenProcess(0x400 | 0x10 | 0x1, False, pid)
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())
    return handle


def kind(handle, allocation, guarded):
    """What an allocation without a file is."""
    head = (ctypes.c_uint32 * 12)()
    kernel32.ReadProcessMemory(
        handle, ctypes.c_void_p(allocation), head, ctypes.sizeof(head), None
    )
    if head[4] == 0xFFEEFFEE:  # A segment of a heap, and which one's.
        return f"heap {head[10] | head[11] << 32:x}"
    return "stack" if guarded else "bitmaps, large blocks, drivers"


def pieces(handle):
    """Private bytes in memory, by allocation."""
    found, names, address = collections.Counter(), {}, 0
    guarded = set()
    region = Region()
    while kernel32.VirtualQueryEx(handle, address, ctypes.byref(region), ctypes.sizeof(region)):
        if region.state == 0x1000:
            pages = region.size // 4096
            for start in range(0, pages, 65536):
                count = min(65536, pages - start)
                entries = (ctypes.c_uint64 * (2 * count))()
                for page in range(count):
                    entries[2 * page] = region.base + (start + page) * 4096
                psapi.QueryWorkingSetEx(handle, entries, ctypes.sizeof(entries))
                own = sum(1 for flags in entries[1::2] if flags & 1 and not flags >> 15 & 1)
                found[region.allocation] += own * 4096
            if region.allocation not in names:
                name = ctypes.create_unicode_buffer(1024)
                psapi.GetMappedFileNameW(handle, region.allocation, name, 1024)
                names[region.allocation] = os.path.basename(name.value)
            if region.protect & 0x100:  # PAGE_GUARD
                guarded.add(region.allocation)
        address = region.base + region.size
    return [
        (size, names[at] or kind(handle, at, at in guarded))
        for at, size in found.most_common()
        if size
    ]


def show(parts, most):
    """Prints the largest pieces, and the sum of each kind."""
    for size, name in parts[:most]:
        print(f"    {size / MB:7.2f} MB  {name}")
    sums, counts = collections.Counter(), collections.Counter()
    for size, name in parts:
        what = "program and libraries" if "." in name else name
        sums[what] += size
        counts[what] += 1
    print("    in all")
    for what, size in sums.most_common():
        print(f"    {size / MB:7.2f} MB  {what} ({counts[what]})")


def measure(exe, home, file, idle, want_map):
    env = dict(os.environ, APOCHROMATIC_HIDDEN=home)
    app = subprocess.Popen(
        [exe] + ([file] if file else []),
        env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    try:
        time.sleep(idle)
        if app.poll() is not None:
            raise SystemExit(f"{exe} ended with {app.returncode}")
        handle = int(app._handle)
        found = counters(handle)
        return (
            {
                "memory (private working set)": found.private_working / MB,
                "working set": found.working / MB,
                "peak working set": found.peak / MB,
                "commit": found.commit / MB,
            },
            windows(app.pid),
            pieces(handle) if want_map else [],
        )
    finally:
        # Only the process started here.
        app.kill()
        app.wait()


def until(done, what, seconds=20):
    end = time.monotonic() + seconds
    while not done():
        if time.monotonic() > end:
            raise SystemExit(f"no {what} after {seconds} s")
        time.sleep(0.05)


def steps(exe, home, files, idle, want_map):
    """Opens and closes the files in one process, measuring in between."""
    env = dict(os.environ, APOCHROMATIC_HIDDEN=home)
    quiet = dict(env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def line(handle, pid, what):
        found = counters(handle)
        print(
            f"  {found.private_working / MB:8.1f} {found.commit / MB:8.1f}"
            f" {found.peak / MB:8.1f} {threads(pid):8}  {what}",
            flush=True,
        )

    def report(what):
        time.sleep(idle)
        if app.poll() is not None:
            raise SystemExit(f"{exe} ended with {app.returncode}")
        line(int(app._handle), app.pid, what)

    def hand_over(*paths):
        """Opens the files, or a start window, and gives the new window."""
        before = app_windows(app.pid)
        subprocess.run([exe, *paths], timeout=20, check=True, **quiet)
        until(lambda: app_windows(app.pid) - before, "window")
        return (app_windows(app.pid) - before).pop()

    app = subprocess.Popen([exe], **quiet)
    try:
        print(f"{exe}\n  {'memory':>8} {'commit':>8} {'peak':>8} {'threads':>8}  MB")
        until(lambda: app_windows(app.pid), "window")
        report("start window")
        for file in files:
            document = hand_over(file)
            report(f"open: {os.path.basename(file)}")
            hand_over()
            user32.PostMessageW(wintypes.HWND(document), 0x10, 0, 0)  # WM_CLOSE
            until(lambda: document not in app_windows(app.pid), "end of the window")
            report("closed, start window")
        for window in app_windows(app.pid):
            user32.PostMessageW(wintypes.HWND(window), 0x10, 0, 0)
        time.sleep(idle)
        handle = int(app._handle)
        if app.poll() is None:
            line(handle, app.pid, "no window")
        else:
            # It gave way to a fresh process in the tray, or simply ended.
            for fresh in started_by(app.pid):
                handle = opened(fresh)
                line(handle, fresh, "no window, started anew")
        if want_map and (app.poll() is None or handle != int(app._handle)):
            show(pieces(handle), 12)
    finally:
        # Only the process started here, and the one it gave way to. Its
        # number stays its own for as long as `app` is held.
        app.kill()
        app.wait()
        for fresh in started_by(app.pid):
            kernel32.TerminateProcess(opened(fresh), 1)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("builds", nargs="+")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--idle", type=float, default=8, help="seconds; a graphics driver"
                        " takes up to 8 to free its own, so 12 or more with --steps")
    parser.add_argument("--file")
    parser.add_argument("--map", action="store_true")
    parser.add_argument("--steps", nargs="+", metavar="FILE")
    options = parser.parse_args()
    options.builds = [os.path.abspath(build) for build in options.builds]
    for build in options.builds:
        # An older build would show its window to whoever is at the computer.
        with open(build, "rb") as program:
            if b"APOCHROMATIC_HIDDEN" not in program.read():
                raise SystemExit(f"{build} cannot run hidden")
    if options.steps:
        for build in options.builds:
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
                files = [os.path.abspath(file) for file in options.steps]
                steps(build, folder, files, options.idle, options.map)
        return
    results = {build: collections.defaultdict(list) for build in options.builds}
    last = {}
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        for turn in range(options.runs + 1):
            for number, build in enumerate(options.builds):
                home = os.path.join(folder, str(number))
                os.makedirs(home, exist_ok=True)
                want_map = options.map and turn == options.runs
                found, sizes, parts = measure(
                    build, home, options.file, options.idle if turn else 4, want_map
                )
                if turn:
                    for name, value in found.items():
                        results[build][name].append(value)
                last[build] = sizes, parts
    for build in options.builds:
        sizes, parts = last[build]
        print(f"{build}  windows: {', '.join(sizes) or 'none'}")
        for name, values in results[build].items():
            print(
                f"  {name:30} {statistics.median(values):7.1f} MB"
                f"  ({min(values):.1f} to {max(values):.1f})"
            )
        if parts:
            show(parts, 16)


if __name__ == "__main__":
    main()
