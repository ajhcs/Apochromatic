"""Readers other than the app, and scanners for text that should not be somewhere.

Nothing here drives the app or decides whose fault a problem is. Checks return
a list of problems, empty when all is well. Page numbers in problems are one-based.
Coordinates are PDF points from the upper-left corner of the page.
"""
import io
import re
import shutil
import subprocess as sp
import sys
import tomllib
import zlib
from pathlib import Path

import pymupdf
import pypdf

WORDS = ('chapter', 'contains', 'specimen', 'number', 'review')


# ---------------------------------------------------------------- finding text in bytes

def numbers(pages):
    return [str(1000 + i) for i in range(1, pages + 1)]


def terms_in(text, pages=12, words=WORDS):
    """The words and page numbers of the generated document found in `text`."""
    low = text.casefold()
    squeezed = re.sub(r'\s+', '', low)
    found = {w for w in words if w in squeezed}
    # Digits also occur in dates, offsets and hashes: take whole numbers only.
    found |= {n for n in numbers(pages)
              if 'number' + n in squeezed or re.search(rf'(?<![\w.]){n}(?!\w|\.\d)', low)}
    return found


ESCAPES = {b'n': b'\n', b'r': b'\r', b't': b'\t', b'b': b'\b', b'f': b'\f'}


def _literal(raw):
    def one(m):
        s = m[1]
        if s.isdigit():
            return bytes([int(s, 8) & 255])
        return b'' if s in (b'\n', b'\r', b'\r\n') else ESCAPES.get(s, s)
    return re.sub(rb'\\([0-7]{1,3}|\r\n|.)', one, raw, flags=re.S)


STRING = re.compile(rb'\(((?:[^()\\]|\\.)*)\)|<([0-9A-Fa-f\s]+)>|([\[\]])', re.S)


def strings_in(blob):
    """Text of PDF strings, one row per string and one per [array], then all joined.

    Viewers show page text through hex strings and arrays split by kerning, so a
    plain search of a decoded stream would miss it.
    """
    rows, array, every = [], None, []
    for m in STRING.finditer(blob):
        if m[3]:
            if array:
                rows.append(b''.join(array))
            array = [] if m[3] == b'[' else None
            continue
        if m[1] is not None:
            value = _literal(m[1])
        else:
            digits = b''.join(m[2].split())
            value = bytes.fromhex((digits + b'0' * (len(digits) % 2)).decode())
        rows.append(value)
        every.append(value)
        if array is not None:
            array.append(value)
    rows.append(b''.join(every))
    # Dropping NUL and the byte order mark reads UTF-16 of plain English too.
    return [r.replace(b'\0', b'').removeprefix(b'\xfe\xff').decode('latin-1') for r in rows if r]


def texts_of(blob):
    """Every way `blob` may spell text: as it is, as UTF-16, and as PDF strings."""
    plain = blob.replace(b'\0', b'').decode('latin-1')
    return [plain, '\n'.join(strings_in(blob))]


def _inflate(blob):
    d = zlib.decompressobj()
    try:
        return d.decompress(blob) + d.flush()
    except zlib.error:
        return b''


def pdf_blobs(data):
    """(place, bytes) for all content, including objects no longer referenced."""
    yield 'raw bytes', data
    # Carve streams out of the raw file. This also sees superseded revisions.
    for m in re.finditer(rb'stream\r?\n', data):
        if data[max(0, m.start() - 3):m.start()] != b'end' and (made := _inflate(data[m.end():])):
            yield f'carved stream at {m.start()}', made
    with pymupdf.open(stream=data, filetype='pdf') as doc:
        yield 'MuPDF metadata', repr((doc.metadata, doc.get_xml_metadata())).encode()
        for x in range(1, doc.xref_length()):
            yield f'MuPDF object {x}', doc.xref_object(x).encode()
            if doc.xref_is_stream(x):
                yield f'MuPDF stream {x}', doc.xref_stream(x) or b''
    reader = pypdf.PdfReader(io.BytesIO(data))
    ids = {n for table in reader.xref.values() for n in table} | set(reader.xref_objStm)
    for n in sorted(ids - {0}):
        made = reader.get_object(pypdf.generic.IndirectObject(n, 0, reader))
        if made is None:
            continue
        yield f'pypdf object {n}', repr(made).encode()
        if isinstance(made, pypdf.generic.StreamObject):
            yield f'pypdf stream {n}', made.get_data()


def terms_in_pdf(data, pages=12, words=WORDS):
    """{term: [places]} of document text anywhere in a PDF."""
    found = {}
    for place, blob in pdf_blobs(data):
        for text in texts_of(blob):
            for term in terms_in(text, pages, words):
                if place not in found.setdefault(term, []):
                    found[term].append(place)
    return found


def squeeze(text):
    return re.sub(r'\s+', '', text.casefold())


def phrase_in_pdf(data, phrase):
    """Places in a PDF where `phrase` occurs, whatever its spacing and case."""
    want = squeeze(phrase)
    return [place for place, blob in pdf_blobs(data) if any(want in squeeze(t) for t in texts_of(blob))]


def _unpacked(data):
    """The bytes of a file and of what it wraps, for the usual compressions."""
    yield 'bytes', data
    if data[:4] == b'PK\x03\x04':
        import zipfile
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for name in z.namelist():
                yield name, z.read(name)
    for name, module in ((b'\x1f\x8b', 'gzip'), (b'BZh', 'bz2'), (b'\xfd7zXZ', 'lzma')):
        if data.startswith(name):
            yield module, __import__(module).decompress(data)
    if data[:1] == b'\x78' and (made := _inflate(data)):
        yield 'zlib', made


def sweep(root, phrase, ignore=(), names=(), pages=12):
    """Look through a folder for document text or `phrase`.

    `ignore` lists files that may hold the phrase. `names` are strings the app may
    keep by design, such as the document's path, removed before the search.
    Returns (problems, inventory). The word "review" alone is not searched for, as
    it names the app's own folder.
    """
    root, problems, inventory = Path(root), [], []
    words = [w for w in WORDS if w != 'review']
    skip = {Path(f) for f in ignore}
    for path in sorted(root.rglob('*')):
        rel = str(path.relative_to(root))
        if terms_in(rel, pages, words) or squeeze(phrase) in squeeze(rel):
            problems.append(f'{rel}: the name quotes the document or note')
        if path.is_symlink() or not path.is_file():
            continue
        try:
            data = path.read_bytes()
        except FileNotFoundError:
            continue
        inventory.append(dict(file=rel, bytes=len(data), mode=oct(path.stat().st_mode & 0o777), magic=data[:4].hex()))
        if path in skip:
            continue
        for place, blob in _unpacked(data):
            if blob[:5] == b'%PDF-':
                terms, note = terms_in_pdf(blob, pages, words), phrase_in_pdf(blob, phrase)
            else:
                texts = texts_of(blob)
                for name in names:
                    texts = [t.replace(name, '') for t in texts]
                terms = set().union(*(terms_in(t, pages, words) for t in texts))
                note = any(squeeze(phrase) in squeeze(t) for t in texts)
            if terms:
                problems.append(f'{rel} ({place}) holds document text: {sorted(terms)}')
            if note:
                problems.append(f'{rel} ({place}) holds the note')
    return problems, inventory


# ---------------------------------------------------------------- the local review file

REVIEW, SOURCE = {'version', 'source', 'comment'}, {'pages', 'bytes', 'modified', 'sample'}
COMMENT = {'id', 'page', 'rect', 'quads', 'contents', 'target'}


def review_problems(text, notes, pages=12):
    """Check a local review holds the schema, the typed notes and nothing else.

    `notes` lists (zero-based page, target, note) in any order.
    """
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as e:
        return [f'not TOML: {e}']
    out = []

    def keys(where, have, want):
        if set(have) != want:
            out.append(f'{where}: unexpected keys {sorted(set(have) - want)}, missing {sorted(want - set(have))}')
        return set(have) == want

    if not keys('review', data, REVIEW) or not keys('source', data['source'], SOURCE):
        return out
    source = data['source']
    if (data['version'], source['pages']) != (1, pages) or type(source['bytes']) is not int:
        out.append(f'unexpected version or source {data["version"], source}')
    # A fixed form for every other string leaves an excerpt nowhere to hide.
    if not re.fullmatch(r'-?\d+', str(source['modified'])) or not re.fullmatch(r'[0-9a-f]{16}', str(source['sample'])):
        out.append(f'source values are not a time and checksum: {source}')
    have = []
    for i, c in enumerate(data['comment']):
        spans = c.get('target') == 'text'
        if not keys(f'comment {i}', c, COMMENT if spans else COMMENT - {'quads'}):
            continue
        have.append((c['page'], c['target'], c['contents']))
        if not re.fullmatch(r'apochromatic-[0-9a-f]+-\d+', c['id']):
            out.append(f'comment {i}: unexpected id {c["id"]!r}')
        if len(c['rect']) != 4 or not all(isinstance(v, (int, float)) for v in c['rect']):
            out.append(f'comment {i}: rect is not four numbers')
        if spans and not re.fullmatch(r'[-+.eE\d\s]+', c['quads']):
            out.append(f'comment {i}: quads are not only numbers')
    if sorted(have) != sorted(notes):
        out.append(f'comments are {sorted(have)[:3]} ({len(have)}), expected {sorted(notes)[:3]} ({len(notes)})')
    rest = text                       # raw text, so TOML remarks count as well
    for note in {n for _, _, n in notes}:
        rest = rest.replace(note, '')
    if terms := terms_in(rest, pages):
        out.append(f'copied document text: {sorted(terms)}')
    return out


def review_quads(comment):
    """Boxes of a stored text target: four or eight numbers a line."""
    rows = [[float(v) for v in row.split()] for row in comment['quads'].splitlines()]
    return [(min(r[::2]), min(r[1::2]), max(r[::2]), max(r[1::2])) for r in rows]


# ---------------------------------------------------------------- page text

def mupdf_text(path):
    with pymupdf.open(path) as doc:
        return [page.get_text().strip() for page in doc]


def pypdf_text(path):
    return [page.extract_text().strip() for page in pypdf.PdfReader(path).pages]


def poppler():
    beside = Path(sys.executable).parent / 'pdftotext'
    return str(beside) if beside.exists() else shutil.which('pdftotext')


def poppler_text(path):
    """Page texts from pdftotext, or None if it is not installed."""
    if not (tool := poppler()):
        return None
    raw = sp.run([tool, '-layout', '-enc', 'UTF-8', str(path), '-'], check=True, capture_output=True, timeout=30).stdout
    return [t.strip() for t in raw.decode().split('\f')[:-1]]


def text_problems(path, expected):
    """Compare every page's text in every reader. Also returns the readers used."""
    out, used = [], {}
    for name, read in (('PyMuPDF', mupdf_text), ('pypdf', pypdf_text), ('pdftotext', poppler_text)):
        have = read(path)
        used[name] = have is not None
        if have is None:
            continue
        if len(have) != len(expected):
            out.append(f'{name} reads {len(have)} pages, not {len(expected)}')
        out += [f'{name} page {i}: {a[:80]!r} instead of {b[:80]!r}'
                for i, (a, b) in enumerate(zip(have, expected), 1) if a != b]
    return out, used


def word_boxes(path):
    """[[(word, box), ...] per page]"""
    with pymupdf.open(path) as doc:
        return [[(w[4], tuple(w[:4])) for w in page.get_text('words')] for page in doc]


# ---------------------------------------------------------------- annotations

def _boxes(points):
    out = []
    for i in range(0, len(points) - 3, 4):
        xs, ys = zip(*points[i:i + 4])
        out.append((min(xs), min(ys), max(xs), max(ys)))
    return out


def mupdf_annotations(path):
    with pymupdf.open(path) as doc:
        return [[dict(type=a.type[1], contents=a.info['content'], rect=tuple(a.rect),
                      quads=_boxes(a.vertices or []) if a.type[1] == 'Highlight' else [])
                 for a in page.annots()] for page in doc]


def pypdf_annotations(path):
    rows = []
    for page in pypdf.PdfReader(path).pages:
        top = float(page.mediabox.top)
        row = []
        for ref in page.get('/Annots') or []:
            a = ref.get_object()
            if a['/Subtype'] == '/Popup':
                continue
            x0, y0, x1, y1 = map(float, a['/Rect'])
            q = [float(v) for v in a.get('/QuadPoints', [])]
            row.append(dict(type=str(a['/Subtype'])[1:], contents=str(a.get('/Contents', '')),
                            rect=(x0, top - y1, x1, top - y0),
                            quads=_boxes([(x, top - y) for x, y in zip(q[::2], q[1::2])])))
        rows.append(row)
    return rows


def union(boxes):
    return (min(b[0] for b in boxes), min(b[1] for b in boxes), max(b[2] for b in boxes), max(b[3] for b in boxes))


def target_problem(boxes, words):
    """Boxes must cover the middle of each target word and stay near the words."""
    if not boxes:
        return 'has no quads'
    for word, (x0, y0, x1, y1) in words:
        x, y = (x0 + x1) / 2, (y0 + y1) / 2
        if not any(a <= x <= c and b <= y <= d for a, b, c, d in boxes):
            return f'misses {word!r}'
    have, want = union(boxes), union([b for _, b in words])
    if any(abs(h - w) > 8 for h, w in zip(have, want)):
        return f'spans {[round(v, 1) for v in have]}, not the words at {[round(v, 1) for v in want]}'


def annotation_problems(path, expected, kind='Highlight'):
    """Check annotations in both readers.

    `expected` has one row per page, each a list of (contents, target words), where
    the words are (word, box) pairs from word_boxes().
    """
    out = []
    for name, read in (('PyMuPDF', mupdf_annotations), ('pypdf', pypdf_annotations)):
        rows = read(path)
        if len(rows) != len(expected):
            out.append(f'{name} reads {len(rows)} pages, not {len(expected)}')
        for i, (have, want) in enumerate(zip(rows, expected), 1):
            at = f'{name} page {i}'
            if len(have) != len(want):
                out.append(f'{at}: {len(have)} annotations, not {len(want)}')
                continue
            for a, (contents, words) in zip(have, want):
                if a['type'] != kind:
                    out.append(f'{at}: a {a["type"]}, not a {kind}')
                if a['contents'] != contents:
                    out.append(f'{at}: contents {a["contents"][:80]!r}, not {contents!r}')
                for label, boxes in (('quads', a['quads']), ('rect', [a['rect']])):
                    if problem := target_problem(boxes, words):
                        out.append(f'{at}: {label} {problem}')
    return out


# ---------------------------------------------------------------- Copy marks

def marks_problems(text, expected):
    """`expected` lists (page, quote, note or None) for each mark, in order."""
    heads = list(re.finditer(r'^(\d+)\. Page (\d+), highlighted', text, re.M))
    if [(int(m[1]), int(m[2])) for m in heads] != [(i, page) for i, (page, *_) in enumerate(expected, 1)]:
        return [f'Copy marks lists {[m[0] for m in heads]}, expected pages {[p for p, *_ in expected]}']
    out = []
    ends = [m.start() for m in heads[1:]] + [len(text)]
    for m, end, (page, quote, note) in zip(heads, ends, expected):
        entry = text[m.start():end]
        if quote not in entry:
            out.append(f'Copy marks page {page} lacks {quote!r}')
        if f'Change: {note or "(not stated)"}\n' not in entry + '\n':
            out.append(f'Copy marks page {page} has the wrong note: {entry[:200]!r}')
    return out
