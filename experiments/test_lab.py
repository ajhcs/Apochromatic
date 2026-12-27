"""Run with python3 -B experiments/test_lab.py. Never write to the project ledger."""
from concurrent.futures import ThreadPoolExecutor
from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import lab


class LedgerTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        ledger = patch.object(lab, "LEDGER", Path(directory.name) / "ledger")
        ledger.start()
        self.addCleanup(ledger.stop)

    def cli(self, *args, status=0):
        out, err = StringIO(), StringIO()
        with patch.object(sys, "argv", ["lab.py", *args]), redirect_stdout(out), redirect_stderr(err):
            try:
                code = lab.main()
            except SystemExit as error:
                code = error.code
        self.assertEqual(code or 0, status, err.getvalue())
        return out.getvalue()

    def test_history_and_followup(self):
        self.cli("idea", "small", "Decode a smaller preview")
        self.cli("result", "small", "mixed", "Faster but blurry", "-s", "12 to 7 ms",
                 "-f", "PNG 1/2", "-t", "two synthetic files, alpha failed")
        self.cli("idea", "alpha", "Test transparency", "--from", "small")
        self.assertNotIn("small", self.cli())
        self.assertIn("alpha", self.cli())
        self.assertIn("small mixed", self.cli("find", "png"))
        self.assertIn("unmeasured", self.cli("show", "small"))
        self.assertEqual(lab.load()["alpha"][0]["parent"], "small")
        self.assertIn("2 topics, 3 records OK", self.cli("check"))

    def test_exit_codes_and_privacy(self):
        self.cli("idea", "csv", "Reduce indexing time")
        for code in (0, 7):
            self.cli("test", "csv", "synthetic", "--", sys.executable, "-c",
                     f"raise SystemExit({code})", "private-argument", status=code)
        self.cli("test", "csv", "missing", "--", "nonexistent-apochromatic-test", status=127)
        rows = lab.load()["csv"][1:]
        self.assertEqual(sorted(r["exit"] for r in rows), [0, 7, 127])
        self.assertTrue(all(r["elapsed_ms"] >= 0 for r in rows))
        self.assertNotIn("private-argument", self.cli("show", "csv"))
        self.assertIn("csv idea (nonzero exits 2)", self.cli())

    def test_parallel_submissions(self):
        self.cli("idea", "jpeg", "Compare decoders")
        proposal = lab.load()["jpeg"][0]
        trials = [dict(proposal, kind="test", text=str(i), exit=0, elapsed_ms=i) for i in range(16)]
        with redirect_stderr(StringIO()), ThreadPoolExecutor(4) as pool:
            list(pool.map(lab.save, trials))
        self.assertCountEqual(lab.load()["jpeg"][1:], trials)
        self.assertEqual(len(self.cli("show", "jpeg").splitlines()), 6)
        with self.assertRaises(FileExistsError):
            lab.save(proposal)
        self.assertEqual(len(list(lab.LEDGER.iterdir())), 17)

    def test_bad_input(self):
        self.cli("idea", "x", "First idea")
        self.cli("idea", "x", "Duplicate", status=2)
        self.cli("idea", "y", "Child", "--from", "missing", status=2)
        self.cli("test", "missing", "never", "--", sys.executable, status=2)
        self.cli("result", "x", "keep", "no checks", status=2)
        for topic, text in [("../x", "unsafe"), ("y", " "), ("z", "too\nlong")]:
            with self.assertRaises(ValueError):
                self.cli("idea", topic, text)
        self.assertEqual(list(lab.load()), ["x"])
        (lab.LEDGER / "broken.json").write_text("{}", encoding="utf-8")
        self.assertIn("First idea", self.cli("show", "x"))
        with self.assertRaisesRegex(ValueError, "broken.json"):
            self.cli("check")

    def test_broken_chain(self):
        self.cli("idea", "a", "Seed")
        self.cli("idea", "b", "Branch", "--from", "a")
        row = lab.load()["a"][0]
        for parent in ("missing", "b"):
            (lab.LEDGER / "a.json").write_text(json.dumps(dict(row, parent=parent)))
            with self.assertRaisesRegex(ValueError, "parent"):
                self.cli("check")

    def test_summary_budget(self):
        for name in "abcdef":
            self.cli("idea", name, "x" * 240)
        lines = self.cli().splitlines()
        self.assertEqual(len(lines), 6)
        self.assertIn("+1 more", lines[-1])
        self.assertTrue(all(len(line) <= 120 for line in lines))


if __name__ == "__main__":
    unittest.main()
