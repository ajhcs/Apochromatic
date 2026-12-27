#!/usr/bin/env python3
"""Apochromatic experiments. Start with ideas, find a topic, or show one history."""
import argparse
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import re
import secrets
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
LEDGER = HERE / "ledger"
OUTCOMES = ("keep", "drop", "mixed", "failed", "blocked")
AXES = ("speed", "formats", "resources")
TOPIC = re.compile(r"[a-z][a-z0-9-]{0,39}")


def validate(row):
    fields = {"topic", "kind", "at", "text", "rev"}
    if not isinstance(row, dict) or not all(isinstance(row.get(k), str) for k in fields):
        raise ValueError("expected topic, kind, at, text and rev")
    topic = row["topic"]
    if not TOPIC.fullmatch(topic) or re.fullmatch(r"con|prn|aux|nul|(?:com|lpt)[1-9]", topic):
        raise ValueError("use a short lowercase topic, e.g. jp2-preview")
    if datetime.fromisoformat(row["at"]).tzinfo is None:
        raise ValueError("missing timezone")
    kind = row["kind"]
    if kind in OUTCOMES or kind == "prior":
        fields.update(AXES, ("tests", "evidence"))
    elif kind == "test":
        for key in ("exit", "elapsed_ms"):
            if type(row.get(key)) is not int:
                raise ValueError(f"missing integer {key}")
        if row["elapsed_ms"] < 0:
            raise ValueError("elapsed time cannot be negative")
    elif kind != "idea":
        raise ValueError("unknown kind")
    if kind in ("idea", "prior") and "parent" in row:
        fields.add("parent")
    numbers = {"exit", "elapsed_ms"} if kind == "test" else set()
    if set(row) != fields | numbers:
        raise ValueError(f"unexpected or missing fields: {sorted(set(row) ^ (fields | numbers))}")
    for key in fields:
        value = row[key]
        if not isinstance(value, str) or not value.strip() or len(value) > 240 or not value.isprintable():
            raise ValueError(f"{key} needs 1-240 printable characters on one line")


def load(only=None):
    topics = {}
    for path in LEDGER.glob("*.json"):
        if only is not None and path.name.partition(".")[0] != only:
            continue
        try:
            row = json.loads(path.read_text(encoding="utf-8"))
            validate(row)
            topic = row["topic"]
            root = row["kind"] in ("idea", "prior")
            name, dot, suffix = path.stem.partition(".")
            if name != topic or (root and dot) or (not root and not re.fullmatch("[0-9a-f]{12}", suffix)):
                raise ValueError("filename does not match topic and kind")
            topics.setdefault(topic, []).append(row)
        except ValueError as error:
            raise ValueError(f"{path.name}: {error}") from error
    for topic, rows in topics.items():
        rows.sort(key=lambda r: (r["kind"] not in ("idea", "prior"), r["at"]))
        if rows[0]["kind"] not in ("idea", "prior"):
            raise ValueError(f"no proposal for {topic}")
    if only is None:
        checked = set()
        for topic in topics:
            seen = set()
            parent = topic
            while parent and parent not in checked:
                if parent in seen or parent not in topics:
                    raise ValueError(f"{topic}: cyclic or missing parent {parent}")
                seen.add(parent)
                parent = topics[parent][0].get("parent")
            checked.update(seen)
    return topics


def save(row):
    validate(row)
    LEDGER.mkdir(exist_ok=True)
    suffix = "" if row["kind"] in ("idea", "prior") else "." + secrets.token_hex(6)
    path = LEDGER / (row["topic"] + suffix + ".json")
    # Publish only complete records. Hard linking also refuses to replace a racing proposal.
    tmp = tempfile.NamedTemporaryFile(dir=LEDGER, mode="w", encoding="utf-8", delete=False)
    try:
        with tmp:
            json.dump(row, tmp, ensure_ascii=False, indent=2)
            tmp.write("\n")
        os.link(tmp.name, path)
    finally:
        os.unlink(tmp.name)
    status = f" exit={row['exit']}" if row["kind"] == "test" else ""
    print(f"experiments/ledger/{path.name}{status}", file=sys.stderr)


def browse(args, topics):
    if args.action == "check":
        print(f"{len(topics)} topics, {sum(map(len, topics.values()))} records OK")
        return
    if args.action == "show":
        rows = topics[args.topic]
        for row in [rows[0], *rows[1:][-args.n:]]:
            print(json.dumps(row, ensure_ascii=False, separators=(",", ":")))
        return
    matches = []
    query = args.query.casefold()
    for topic, rows in topics.items():
        last = next(r for r in reversed(rows) if r["kind"] != "test")
        if args.action == "ideas" and last["kind"] != "idea":
            continue
        if not query or any(query in str(v).casefold() for r in rows for v in r.values()):
            failures = sum(r.get("exit", 0) != 0 for r in rows)
            flag = f" (nonzero exits {failures})" if failures else ""
            line = f"{topic} {last['kind']}{flag}  {last['text']}"
            matches.append((rows[-1]["at"], line))
    for _, line in sorted(matches, reverse=True)[:args.n]:
        print(line if len(line) <= 120 else line[:117] + "...")
    if len(matches) > args.n:
        print(f"+{len(matches) - args.n} more (-n N)")
    if not matches:
        print("No matches.")


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    commands = parser.add_subparsers(dest="action", required=True)
    commands.add_parser("check", help="validate records and links")
    for name, description in [
        ("ideas", "open proposals (default)"),
        ("find", "search all records, one line per topic"),
        ("show", "proposal and recent entries"),
    ]:
        p = commands.add_parser(name, help=description)
        if name == "show":
            p.add_argument("topic")
        else:
            p.add_argument("query", nargs="?", default="")
        p.add_argument("-n", type=int, default=5)
    idea = commands.add_parser("idea", help="propose a new topic")
    test = commands.add_parser("test", help="run a command and log label, time and exit code")
    result = commands.add_parser("result", help="summarize a trial, including negative results")
    for p in (idea, test, result):
        p.add_argument("topic")
    idea.add_argument("text")
    idea.add_argument("--from", dest="parent", metavar="TOPIC")
    test.add_argument("text", metavar="LABEL")
    test.add_argument("command", nargs=argparse.REMAINDER, help="-- COMMAND [ARGS...]")
    result.add_argument("decision", choices=OUTCOMES)
    result.add_argument("text")
    for field in AXES:
        result.add_argument("-" + field[0], "--" + field, default="unmeasured")
    result.add_argument("-t", "--tests", required=True, help="setup, checks and outcomes")
    result.add_argument("-e", "--evidence", default="inline", help="report, fixture or replay path")
    args = parser.parse_args(sys.argv[1:] or ["ideas"])
    topics = load(args.topic if args.action in ("show", "test", "result") else None)
    if getattr(args, "n", 1) < 1:
        parser.error("-n must be positive")
    if args.action == "idea":
        if args.topic in topics:
            parser.error("topic exists, use show or pick a new name")
        if args.parent is not None and args.parent not in topics:
            parser.error("unknown parent")
    elif hasattr(args, "topic") and args.topic not in topics:
        parser.error("unknown topic, use idea first")
    if args.action in ("ideas", "find", "show", "check"):
        return browse(args, topics)

    rev = subprocess.check_output(["git", "describe", "--always", "--dirty", "--exclude=*",
                                   "--abbrev=12"], cwd=HERE, text=True).strip()
    row = dict(topic=args.topic, kind=args.action, text=args.text,
               at=datetime.now(timezone.utc).isoformat(), rev=rev)
    status = 0
    if args.action == "idea" and args.parent:
        row["parent"] = args.parent
    if args.action == "result":
        row.update(kind=args.decision, tests=args.tests, evidence=args.evidence)
        row.update({field: getattr(args, field) for field in AXES})
    if args.action == "test":
        if not args.command:
            parser.error("supply -- COMMAND [ARGS...]")
        validate(dict(row, exit=0, elapsed_ms=0))
        start = time.monotonic()
        try:
            status = subprocess.run(args.command).returncode
        except OSError as error:
            print(error, file=sys.stderr)
            status = 127
        except KeyboardInterrupt:
            status = 130
        row.update(exit=status, elapsed_ms=round((time.monotonic() - start) * 1000))
    save(row)
    return status if status >= 0 else 128 - status


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        sys.exit(f"ledger: {error}")
