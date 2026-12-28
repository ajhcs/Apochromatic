"""Run with python3 -B experiments/link-layout/test_layout.py."""
import io
import json
from pathlib import Path
import tarfile
import tempfile
from types import SimpleNamespace
import unittest

from layout import digest, functions, hot_order, read_sites, relink, unpack


class LayoutTests(unittest.TestCase):
    def test_only_named_text_inputs_and_real_instruction_addresses_count(self):
        with tempfile.TemporaryDirectory() as folder:
            linker_map = Path(folder) / "map"
            linker_map.write_text(
                "  100 100 50 16 .text\n"
                "  100 100 20 16         x.o:(.text.first)\n"
                "  100 100 20 1                 first\n"
                "  100 100 20 1                 alias\n"
                "  130 130 7 1         y.o:(.text.second)\n"
                "  130 130 7 1                 second\n"
                "  150 150 3 1 .data\n"
                "  150 150 3 1         z.o:(.data)\n"
                "  150 150 3 1                 unrelated\n"
            )
            table = functions(linker_map)
        self.assertEqual(table, {0x100: (0x120, "first"), 0x130: (0x137, "second")})
        trace = [b"IN:\n", b"0x111f: add\n", b"0x1120: sub\n", b"0x1137: ret\n"]
        self.assertEqual(read_sites(trace, 0x1000, sorted(table), table), {0x100})

    def test_majority_and_original_addresses_stabilize_order(self):
        sections = {i: (i + 1, str(i)) for i in range(6)}
        traces = [
            [{1, 2, 4}, {2, 4, 1}, {2, 5, 1}],
            [{4, 3, 0}, {1, 0, 4}, {0}],
        ]
        expected = ["1", "2", "4", "0"]
        self.assertEqual(hot_order(traces, sections), expected)
        self.assertEqual(hot_order([runs[::-1] for runs in traces], sections), expected)

    def test_response_keeps_input_paths_and_moves_replay_output(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            archive = work / "link.tar"
            raw = b"--chroot .\n-o program\nfile.o\n--Map layout.map\n-z now\n"
            with tarfile.open(archive, "w") as tar:
                info = tarfile.TarInfo("link/response.txt")
                info.size = len(raw)
                tar.addfile(info, io.BytesIO(raw))
            result = unpack(archive, work / "scratch")
            self.assertEqual((result / "replay.rsp").read_text(), "--chroot .\nfile.o\n-z now\n")

    def test_replay_checks_inputs_and_refuses_to_clobber_an_existing_file(self):
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            args = SimpleNamespace(work=work, binary=work / "binary", output=work / "output")
            args.binary.write_bytes(b"reference")
            args.output.write_bytes(b"keep")
            order = work / "order.txt"
            order.write_text("function\n")
            receipt = {"baseline": digest(args.binary), "order": digest(order)}
            (work / "profile.json").write_text(json.dumps(receipt))
            with self.assertRaises(FileExistsError):
                relink(args)
            args.binary.write_bytes(b"other")
            with self.assertRaises(ValueError):
                relink(args)
            args.binary.write_bytes(b"reference")
            order.write_text("different\n")
            with self.assertRaises(ValueError):
                relink(args)
            self.assertEqual(args.output.read_bytes(), b"keep")


if __name__ == "__main__":
    unittest.main()
