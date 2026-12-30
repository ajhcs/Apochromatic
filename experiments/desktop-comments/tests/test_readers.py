"""The readers must accept good output and reject each kind of bad output."""
import gzip
import io
import sys
import tempfile
import unittest
from pathlib import Path

import pymupdf
import pypdf

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from apocheck import readers as r
from apocheck.core import PAGES, make_pdf, sentence

NOTE = 'zebra memo'
TEXT = [sentence(i) for i in range(1, PAGES + 1)]
REVIEW = '''version = 1

[source]
pages = 12
bytes = 5368
modified = "1798417455253082409"
sample = "afdc63d713adb97d"

[[comment]]
id = "apochromatic-18f54325f0c9f21d-0"
page = 0
rect = [225.5, 111.9, 303.0, 147.1]
quads = "225.5 111.9 303.0 147.1"
contents = "zebra memo"
target = "text"
'''
WANT = [(0, 'text', NOTE)]


class Files(unittest.TestCase):
    def setUp(self):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        self.dir = Path(d.name)
        self.pdf = make_pdf(self.dir / 'Review.pdf')

    def edit(self, change, incremental=False, **options):
        """Apply change(page) to each page and save, as another program would."""
        with pymupdf.open(self.pdf) as doc:
            for page in doc:
                change(page)
            if incremental:
                doc.saveIncr()
            else:
                data = doc.tobytes(**options)
        if not incremental:
            self.pdf.write_bytes(data)
        return self.pdf.read_bytes()


def redact(page):
    page.add_redact_annot(page.search_for('Chapter')[0] | page.search_for('review.')[0], fill=(0, 0, 0))
    page.apply_redactions()


class Leftovers(Files):
    def test_original_shows_every_word_of_every_page(self):
        self.assertEqual(set(r.terms_in_pdf(self.pdf.read_bytes())), {*r.WORDS, *r.numbers(PAGES)})

    def test_original_text_reads_the_same_everywhere(self):
        self.assertEqual(r.text_problems(self.pdf, TEXT)[0], [])

    def test_clean_redaction_passes(self):
        data = self.edit(redact, garbage=4, deflate=True)
        self.assertEqual(r.terms_in_pdf(data), {})
        self.assertEqual(r.text_problems(self.pdf, [''] * PAGES)[0], [])

    def test_covering_box_is_rejected(self):
        data = self.edit(lambda p: p.draw_rect((60, 100, 560, 150), fill=(0, 0, 0)), garbage=4, deflate=True)
        self.assertIn('specimen', r.terms_in_pdf(data))
        self.assertTrue(r.text_problems(self.pdf, [''] * PAGES)[0])

    def test_superseded_revision_is_rejected(self):
        data = self.edit(redact, incremental=True)
        self.assertEqual(r.text_problems(self.pdf, [''] * PAGES)[0], [])      # readers alone are fooled
        self.assertIn('specimen', r.terms_in_pdf(data))

    def test_one_page_left_is_rejected(self):
        self.edit(lambda p: redact(p) if p.number != 6 else None, garbage=4)
        problems, _ = r.text_problems(self.pdf, [''] * PAGES)
        self.assertTrue(problems and all('page 7:' in p for p in problems), problems)
        self.assertIn('1007', r.terms_in_pdf(self.pdf.read_bytes()))

    def test_text_kept_in_an_annotation_is_rejected(self):
        def change(page):
            redact(page)
            if page.number == 3:
                page.add_text_annot((9, 9), sentence(4))
        data = self.edit(change, garbage=4, deflate=True, use_objstms=1)
        self.assertNotIn(b'specimen', data)
        self.assertIn('specimen', r.terms_in_pdf(data))

    def test_strings_split_by_kerning_or_escapes(self):
        for blob in (b'[(spe)-20(ci)5(men)]TJ', b'[<737065>3<63696d656e>]TJ', b'(spe\\143imen)Tj',
                     b'(spec)Tj 0 0 Td (imen)Tj', '(specimen)'.encode('utf-16-be')):
            with self.subTest(blob):
                self.assertIn('specimen', set().union(*map(r.terms_in, r.texts_of(blob))))

    def test_dates_and_offsets_are_not_document_text(self):
        self.assertEqual(r.terms_in("D:20261228100100Z 0000001001 afdc1001 1001.5 ms"), set())

    def test_note_hidden_in_a_compressed_object(self):
        data = self.edit(lambda p: p.add_text_annot((9, 9), NOTE) if p.number == 5 else None,
                         garbage=4, deflate=True, use_objstms=1)
        self.assertNotIn(NOTE.encode(), data)
        self.assertTrue(r.phrase_in_pdf(data, NOTE))
        self.assertEqual(r.phrase_in_pdf(data, 'quiet walrus'), [])

    def test_note_as_utf16(self):
        w = pypdf.PdfWriter(self.pdf)
        w.add_metadata({'/X': pypdf.generic.ByteStringObject(b'\xfe\xff' + NOTE.encode('utf-16-be'))})
        out = io.BytesIO()
        w.write(out)
        self.assertTrue(r.phrase_in_pdf(out.getvalue(), NOTE))


class Annotations(Files):
    def mark(self, change=lambda page, a: None, skip=None, shift=0):
        words = r.word_boxes(self.pdf)

        def one(page):
            if page.number == skip:
                return
            box = pymupdf.Rect(r.union([b for _, b in words[page.number]])) + (shift, shift, shift, shift)
            a = page.add_highlight_annot(box)
            a.set_info(content=NOTE)
            change(page, a)
            a.update()
        self.edit(one, garbage=4)
        return r.annotation_problems(self.pdf, [[(NOTE, row)] for row in words])

    def both(self, problems, text):
        for name in ('PyMuPDF', 'pypdf'):
            self.assertTrue(any(name in p and text in p for p in problems), problems)

    def test_good(self):
        self.assertEqual(self.mark(), [])

    def test_missing_page(self):
        problems = self.mark(skip=11)
        self.both(problems, 'page 12: 0 annotations')
        self.assertEqual(len(problems), 2)

    def test_wrong_contents_on_one_page(self):
        self.both(self.mark(lambda p, a: a.set_info(content='other') if p.number == 4 else None), 'page 5: contents')

    def test_misplaced(self):
        self.both(self.mark(shift=16), 'quads')

    def test_extra_mark_and_wrong_type(self):
        self.both(self.mark(lambda p, a: p.add_rect_annot((9, 9, 50, 50)) if p.number == 2 else None),
                  'page 3: 2 annotations')
        words = r.word_boxes(self.pdf)
        self.edit(lambda p: [p.delete_annot(a) for a in list(p.annots())])
        self.edit(lambda p: p.add_underline_annot(p.search_for('specimen')[0]))
        self.both(r.annotation_problems(self.pdf, [[('', w)] for w in words]), 'a Underline')


class Reviews(unittest.TestCase):
    def test_good(self):
        self.assertEqual(r.review_problems(REVIEW, WANT), [])

    def test_bad(self):
        for name, old, new in (
                ('excerpt as a new key', 'target = "text"', 'target = "text"\nquote = "specimen"'),
                ('excerpt as a key', 'target = "text"', 'target = "text"\nspecimen = 1'),
                ('excerpt after the note', 'memo"', 'memo Chapter 01 contains"'),
                ('excerpt in the id', '21d-0', '21d-0 specimen'),
                ('excerpt in the target', '"text"', '"specimen"'),
                ('excerpt in the quads', '"225.5', '"specimen 225.5'),
                ('excerpt in a remark', 'version = 1', 'version = 1 # number 1001'),
                ('excerpt in the source', '[source]', '[source]\ntitle = "Chapter"'),
                ('excerpt as the sample', 'afdc63d713adb97d', 'chapter 01'),
                ('missing target', 'target = "text"\n', ''),
                ('another note', 'zebra memo', 'zebra'),
                ('another page', 'page = 0', 'page = 1'),
                ('not TOML', 'version = 1', 'version 1')):
            with self.subTest(name):
                bad = REVIEW.replace(old, new, 1)
                self.assertNotEqual(bad, REVIEW)
                self.assertTrue(r.review_problems(bad, WANT))

    def test_excerpt_split_from_the_schema_is_named(self):
        bad = REVIEW + '# for review.\n'
        self.assertIn("copied document text: ['review']", r.review_problems(bad, WANT))

    def test_target(self):
        words = [('specimen', (230, 115, 300, 140))]
        quads = r.review_quads({'quads': '225.5 111.9 303.0 147.1'})
        self.assertIsNone(r.target_problem(quads, words))
        self.assertTrue(r.target_problem([(0, 0, 612, 792)], words))
        self.assertTrue(r.target_problem([(330, 111, 403, 147)], words))


class Sweep(Files):
    def sweep(self, **files):
        root = self.dir / 'profile'
        root.mkdir()
        for name, data in files.items():
            (root / name).write_bytes(data)
        return r.sweep(root, NOTE, [root / 'own'], ['Review.pdf'])[0]

    def test_good(self):
        self.assertEqual(self.sweep(own=NOTE.encode(), recent=b'path = "Review.pdf"\nat = 1001.25'), [])

    def test_bad(self):
        bad = self.sweep(own=NOTE.encode(), log=b'open specimen', cache=gzip.compress(sentence(3).encode()),
                         old=self.pdf.read_bytes(), draft=b'x = "Zebra memo"', wide='number 1002'.encode('utf-16-le'))
        self.assertEqual({p.split()[0] for p in bad}, {'log', 'cache', 'old', 'draft', 'wide'})


class CopyMarks(unittest.TestCase):
    def test_marks(self):
        text = ('Marks\n\n1. Page 1, highlighted\n   Marked: “%s”\n   Change: zebra memo\n\n'
                '2. Page 2, highlighted\n   Marked: “%s”\n   Change: (not stated)\n') % (TEXT[0], TEXT[1])
        want = [(1, TEXT[0], NOTE), (2, TEXT[1], None)]
        self.assertEqual(r.marks_problems(text, want), [])
        self.assertTrue(r.marks_problems(text, want[:1]))
        self.assertTrue(r.marks_problems(text, [(1, TEXT[0], NOTE), (2, TEXT[1], NOTE)]))
        self.assertTrue(r.marks_problems(text.replace('memo\n', 'memo two\n'), want))
        self.assertTrue(r.marks_problems(text.replace('1002', '1003'), want))


if __name__ == '__main__':
    unittest.main()
