#!/usr/bin/env python3
"""Times launches of one or more builds, turn by turn (Windows).

    python scripts/startup-time.py [--runs N] [--file F] [--idle S] EXE[,ENV=VALUE...]...

Each build starts with settings, state and an instance name of its own in a
temporary folder, so a running Apochromatic is never touched. The first round
is not counted. For each step the best and the median time since the process
was asked for are printed; for a build without `apochromatic::startup` nothing is.

A launch over 3 s is printed with its steps, so a rare wait can be found.
Needs psutil.
"""
import argparse
import collections
import os
import re
import statistics
import subprocess
import tempfile
import threading
import time

import psutil

SLOW = 3000
LIMIT = 20
STEP = re.compile(r"\s*([\d.]+) ms  (.*)")


def launch(build, home, file, idle):
    exe, *extra = build.split(",")
    env = dict(os.environ, APPDATA=home, LOCALAPPDATA=home, USERNAME=f"startup-{os.getpid()}")
    env.update(pair.split("=", 1) for pair in extra)
    env["APOCHROMATIC_STARTUP"] = str(time.time_ns() // 1000)
    command = [exe] + ([file] if file else [])
    # Shown without being activated, not to take the keyboard.
    quiet = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=4)
    app = subprocess.Popen(command, env=env, stderr=subprocess.PIPE, text=True, startupinfo=quiet)
    steps, done = [], threading.Event()

    def read():
        drawn = file is None
        for line in app.stderr:
            if match := STEP.match(line):
                steps.append((match[2], float(match[1])))
                drawn |= match[2] == "picture drawn"
                if match[2] == "presented" and drawn and not done.is_set():
                    steps.append(("first picture", float(match[1])))
                    done.set()

    threading.Thread(target=read, daemon=True).start()
    finished = done.wait(LIMIT)
    found = {}
    try:
        process = psutil.Process(app.pid)
        found["CPU ms, first picture"] = sum(process.cpu_times()[:2]) * 1000
        time.sleep(idle)
        memory = process.memory_full_info()
        found["own MB, idle"] = memory.uss / 2**20
        found["working set MB, idle"] = memory.wset / 2**20
        found["private MB, idle"] = memory.private / 2**20
        found["threads, idle"] = process.num_threads()
    except psutil.NoSuchProcess:
        finished = False
    # Only the process started here.
    app.kill()
    app.wait()
    for step, at in steps:
        found.setdefault(step, at)
    if not finished or found["first picture"] > SLOW:
        print(f"SLOW {build}: " + ", ".join(f"{step} {at:.0f}" for step, at in steps[:30]))
    return found


def main():
    arguments = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    arguments.add_argument("builds", nargs="+")
    arguments.add_argument("--runs", type=int, default=10)
    arguments.add_argument("--file")
    arguments.add_argument("--idle", type=float, default=3)
    options = arguments.parse_args()
    results = collections.defaultdict(lambda: collections.defaultdict(list))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as home:
        for round_ in range(options.runs + 1):
            for build in options.builds:
                found = launch(build, home, options.file, options.idle)
                # The killed process may hold the pipe a moment longer.
                time.sleep(1)
                if round_:
                    for step, value in found.items():
                        results[build][step].append(value)
    for build, steps in results.items():
        print(f"\n{build}\n{'best':>9} {'median':>9}")
        for step, values in sorted(steps.items(), key=lambda item: statistics.median(item[1])):
            print(f"{min(values):9.1f} {statistics.median(values):9.1f}  {step}  ({len(values)})")


if __name__ == "__main__":
    main()
