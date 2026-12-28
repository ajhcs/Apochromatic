#!/usr/bin/env python3
"""Build-time experiment for native x86-64 Linux builds. Run from the repository root."""

import argparse
import bisect
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            sha.update(chunk)
    return sha.hexdigest()


def functions(link_map):
    """Match one unambiguous symbol to each input section in an LLD map."""
    row = re.compile(r"^\s*([0-9a-f]+)\s+[0-9a-f]+\s+([0-9a-f]+)\s+\d+( +)(\S.*)$")
    active = False
    current = None
    sections = {}
    with link_map.open(encoding="utf-8") as lines:
        for line in lines:
            match = row.match(line.rstrip())
            if not match:
                continue
            address, size, gap, name = match.groups()
            if len(gap) == 1:
                active = name == ".text"
                current = None
                continue
            if not active:
                continue
            start, length = int(address, 16), int(size, 16)
            if ":(" in name and name.endswith(")"):
                section = name.rsplit(":(", 1)[1]
                current = (start, start + length) if section.startswith(".text") and length else None
            elif (
                current and current[0] == start and length and not name.startswith((".L", "$"))
                and not any(char.isspace() for char in name)
            ):
                sections.setdefault(start, (current[1], name))
    if not sections:
        raise ValueError("No named text sections found. Use LLD with --no-demangle and -Map.")
    return sections


def read_sites(stream, base, starts, sections):
    """Guest addresses are relative to the executable's randomized load address."""
    found = set()
    for line in stream:
        if not line.startswith(b"0x"):
            continue
        pc = int(line.partition(b":")[0], 16) - base
        i = bisect.bisect_right(starts, pc) - 1
        if i >= 0 and pc < sections[starts[i]][0]:
            found.add(starts[i])
    return found


def bias(pid, exe):
    # QEMU maps guest machine code as read-only data on the host.
    for row in Path(f"/proc/{pid}/maps").read_text().splitlines():
        fields = row.split(maxsplit=5)
        if len(fields) == 6 and fields[5] == str(exe) and int(fields[2], 16) == 0:
            return int(fields[0].partition("-")[0], 16)
    raise RuntimeError("No mapped guest executable")


def sample_inputs(folder, python):
    """Only the repository examples and generated text enter training."""
    subprocess.run([python, "-B", "scripts/make-samples.py", folder], check=True)
    text = folder / "Example.txt"
    text.write_text("Café, Ελληνικά, العربية and 日本語.\n" * 5000, encoding="utf-8")
    return [
        None,
        Path("crates/apochromatic/assets/Markup playground.pdf").resolve(strict=True),
        folder / "Night under the stars.pptx",
        text,
        folder / "Comet Hill.jpg",
        folder / "Observing list.md",
        folder / "Observing log.xlsx",
        folder / "Field report.docx",
        folder / "A Night Under the Stars.epub",
        Path("docs/screenshots/book-dark.png").resolve(strict=True),
    ]


def trace(exe, qemu, case, folder, starts, sections):
    # Keep sockets short. The profile and instruction log are private to this launch.
    with (
        tempfile.TemporaryDirectory(prefix="apo-") as home,
        tempfile.NamedTemporaryFile(dir=folder) as log,
        tempfile.TemporaryFile(dir=folder) as events,
    ):
        env = os.environ.copy()
        for key in ("DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY", "WAYLAND_SOCKET",
                    "APOCHROMATIC_HIDDEN", "APOCHROMATIC_BENCH", "APOCHROMATIC_SHEET_BENCH"):
            env.pop(key, None)
        for key in ("CONFIG_HOME", "RUNTIME_DIR", "STATE_HOME", "DATA_HOME", "CACHE_HOME"):
            env["XDG_" + key] = home
        env.update(HOME=home, ICED_BACKEND="tiny-skia", APOCHROMATIC_LANG="en",
                   APOCHROMATIC_STARTUP=str(time.time_ns() // 1000))
        command = [qemu, "-d", "in_asm", "-D", log.name, exe]
        if case:
            command.extend(["--", case])
        picture = case and case.suffix not in (".txt", ".md")
        proc = subprocess.Popen(command, env=env, stdout=events, stderr=subprocess.STDOUT)
        try:
            end = time.monotonic() + 60
            while time.monotonic() < end:
                time.sleep(0.1)
                output = os.pread(events.fileno(), 1 << 20, 0)
                if proc.poll() is not None or b"panicked" in output or b"without single instance" in output:
                    raise RuntimeError(output[-1200:].decode(errors="replace"))
                frames = output.partition(b"picture drawn")[2] if picture else output
                if b" ms  presented" in frames:
                    break
            else:
                raise RuntimeError("Timed out waiting for the synthetic document")
            time.sleep(1)
            base = bias(proc.pid, exe)
        finally:
            if proc.poll() is None:
                proc.terminate()
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
        log.seek(0)
        found = read_sites(log, base, starts, sections)
        if len(found) < 100:
            raise RuntimeError("Incomplete QEMU instruction trace")
        return found


def hot_order(samples, sections):
    # Prefer a majority of repeated traces. Break ties by the original layout,
    # avoiding dependence on the order in which worker threads were scheduled.
    first = {}
    for scenario, traces in enumerate(samples):
        counts = Counter(addr for trace in traces for addr in trace)
        for addr, count in counts.items():
            if count * 2 > len(traces):
                first.setdefault(addr, scenario)
    keys = sorted(first, key=lambda addr: (first[addr], addr))
    return list(dict.fromkeys(sections[addr][1] for addr in keys))


def profile(args):
    if not args.qemu or not os.environ.get("DISPLAY"):
        raise RuntimeError("Run inside Xvfb with qemu-x86_64 or --qemu PATH")
    if args.runs < 1 or args.runs % 2 == 0:
        raise ValueError("Choose an odd positive number of runs")
    exe = args.binary.resolve(strict=True)
    with exe.open("rb") as stream:
        header = stream.read(20)
    if not header.startswith(b"\x7fELF\x02\x01") or header[16:20] != b"\x03\0\x3e\0":
        raise ValueError("This recipe requires a Linux x86-64 position-independent executable")
    sections = functions(args.map)
    starts = sorted(sections)
    work = args.work.resolve()
    work.mkdir()
    samples = []
    with tempfile.TemporaryDirectory(dir=work) as folder:
        for case in sample_inputs(Path(folder), args.sample_python):
            runs = [trace(exe, args.qemu, case, work, starts, sections) for _ in range(args.runs)]
            samples.append(runs)
            print(case.suffix if case else "welcome", [len(r) for r in runs], flush=True)
    names = hot_order(samples, sections)
    order = work / "order.txt"
    order.write_text("".join(name + "\n" for name in names), encoding="utf-8")
    receipt = {
        "baseline": digest(exe), "order": digest(order), "map": digest(args.map),
        "symbols": len(names), "cases": len(samples), "runs": args.runs,
        "emulator": subprocess.check_output([args.qemu, "--version"], text=True).splitlines()[0],
    }
    (work / "profile.json").write_text(json.dumps(receipt, indent=2) + "\n")
    print(json.dumps(receipt))


def unpack(archive, folder):
    # Trust only archives made by this local build, never downloaded link jobs.
    if not hasattr(tarfile, "data_filter"):
        raise RuntimeError("Use a patched Python 3.10+ with tarfile extraction filters")
    with tarfile.open(archive) as tar:
        if any(not (item.isfile() or item.isdir()) for item in tar.getmembers()):
            raise ValueError("Unexpected linker input archive entry")
        tar.extractall(folder, filter="data")
    response, = folder.glob("*/response.txt")
    options = response.read_text().splitlines()
    if "--chroot ." not in options:
        raise ValueError("Missing LLD reproduction root")
    # The map is already captured. Direct both replay outputs to scratch.
    stripped = [arg for arg in options if not arg.startswith(("--Map ", "-o "))]
    (response.parent / "replay.rsp").write_text("\n".join(stripped) + "\n")
    return response.parent


def relink(args):
    work = args.work.resolve(strict=True)
    receipt = json.loads((work / "profile.json").read_text())
    if digest(args.binary) != receipt["baseline"] or digest(work / "order.txt") != receipt["order"]:
        raise ValueError("Baseline or symbol order changed since profiling")
    if args.output.exists():
        raise FileExistsError(args.output)
    lld = args.linker
    if not lld:
        lib = subprocess.check_output(["rustc", "--print", "target-libdir"], text=True).strip()
        lld = Path(lib).parent / "bin" / "rust-lld"
    # Keep the invocation name. ld.lld can be a symlink to the generic driver.
    linker = [lld.absolute()] + (["-flavor", "gnu"] if lld.name == "rust-lld" else [])
    with tempfile.TemporaryDirectory(dir=work) as scratch:
        tree = unpack(args.archive, Path(scratch))
        subprocess.run([*linker, "@replay.rsp", "-o", "original"], cwd=tree, check=True)
        if digest(tree / "original") != receipt["baseline"]:
            raise RuntimeError("Replay differs from the original binary")
        shutil.copyfile(work / "order.txt", tree / "profile.order")
        for name in ("candidate", "repeat"):
            subprocess.run(
                [*linker, "@replay.rsp", "--symbol-ordering-file=profile.order",
                 "--no-warn-symbol-ordering", "-o", name], cwd=tree, check=True,
            )
        candidate = tree / "candidate"
        repeat = digest(tree / "repeat")
        if digest(candidate) != repeat:
            raise RuntimeError("Repeated ordered links produced different output")
        if repeat == receipt["baseline"]:
            raise RuntimeError("No change in layout")
        version = subprocess.check_output([tree / "original", "--version"])
        if subprocess.check_output([candidate, "--version"]) != version:
            raise RuntimeError("Version changed")
        with candidate.open("rb") as source, args.output.open("xb") as result:
            shutil.copyfileobj(source, result)
        args.output.chmod(0o700)
    print(json.dumps({
        "baseline": receipt["baseline"], "candidate": digest(args.output), "repeat": repeat,
    }))


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(required=True)
    train = modes.add_parser("profile", help="Record synthetic startup traces")
    train.add_argument("binary", type=Path)
    train.add_argument("map", type=Path)
    train.add_argument("work", type=Path, help="New disposable profile directory")
    train.add_argument("--qemu", default=shutil.which("qemu-x86_64") or shutil.which("qemu-x86_64-static"))
    train.add_argument("--sample-python", default=sys.executable)
    train.add_argument("--runs", type=int, default=3)
    train.set_defaults(function=profile)
    link = modes.add_parser("link", help="Verify the original link and write a separate candidate")
    link.add_argument("binary", type=Path)
    link.add_argument("archive", type=Path)
    link.add_argument("work", type=Path)
    link.add_argument("output", type=Path)
    link.add_argument("--linker", type=Path, help="The original rust-lld or ld.lld")
    link.set_defaults(function=relink)
    args = parser.parse_args()
    args.function(args)


if __name__ == "__main__":
    main()
