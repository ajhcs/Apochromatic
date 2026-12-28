"""The page comparison must notice the smallest change anywhere but under pdf-append's highlight."""
import tempfile
import unittest
from pathlib import Path

from apocheck.cases.embedded import compare_pages, pages_drawn
from apocheck.core import AppDefect, make_pdf


class ComparePages(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with tempfile.TemporaryDirectory() as folder:
            cls.pages = pages_drawn(make_pdf(Path(folder) / 'a.pdf', 3), True)

    def changed(self, page, levels):
        """The pages with one colour sample of `page` moved by `levels`."""
        now = [(pixels.copy(), content) for pixels, content in self.pages]
        now[page][0][1000] -= levels
        return now

    def rejects(self, now, highlighted=None):
        with self.assertRaises(AppDefect):
            compare_pages(self.pages, now, highlighted)

    def test_untouched_pages_must_match_exactly(self):
        compare_pages(self.pages, self.changed(0, 0))
        for page in range(3):
            self.rejects(self.changed(page, 1))
        self.rejects(self.pages[:2])

    def test_only_the_highlighted_page_may_differ_by_one_level(self):
        compare_pages(self.pages, self.changed(0, 1), highlighted=0)
        self.rejects(self.changed(0, 2), highlighted=0)
        self.rejects(self.changed(1, 1), highlighted=0)
        self.rejects(self.changed(2, 1), highlighted=0)

    def test_the_highlighted_page_keeps_its_content_stream(self):
        pixels, content = self.pages[0]
        self.rejects([(pixels, content + b' ')] + self.pages[1:], highlighted=0)


if __name__ == '__main__':
    unittest.main()
