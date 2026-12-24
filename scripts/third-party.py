"""Writes the lists of everything Apochromatic is built from:

    docs/THIRD-PARTY.md            each component, its license and its use
    docs/THIRD-PARTY-LICENSES.txt  the copyright notices and license texts
    docs/CREDITS.md                the credits, from site/credits.html
    site/crates.html               the list of crates on the credits page

Run from the repository root after changing dependencies or the credits
page. It reads the crates' sources, so fetch them first:

    cargo fetch --locked
    python3 scripts/third-party.py
"""

import html
import json
import re
import struct
import subprocess
import zlib
from collections import defaultdict
from html.parser import HTMLParser
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COMPONENTS = ROOT / "docs" / "THIRD-PARTY.md"
LICENSES = ROOT / "docs" / "THIRD-PARTY-LICENSES.txt"
CREDITS = ROOT / "docs" / "CREDITS.md"
PAGE = ROOT / "site" / "credits.html"
CRATES = ROOT / "site" / "crates.html"

# What the releases are built for. A crate that only another system needs
# is not part of Apochromatic.
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "riscv64gc-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
]

# What is built in or shipped but is not a Rust crate, and the crates kept
# here as changed copies.
BUNDLED = [
    ("prev", "AGPL-3.0-or-later", "the app Apochromatic grew from, by Scramble Tools", "https://github.com/scrambletools/prev"),
    ("MuPDF", "AGPL-3.0-or-later", "PDF engine, built from source through the mupdf crate", "https://mupdf.com"),
    ("Rust standard library", "MIT OR Apache-2.0", "part of every Rust program", "https://www.rust-lang.org"),
    ("libheif", "LGPL-3.0-or-later", "HEIC and AVIF decoding; bundled on Windows, macOS and in the Flatpak, the system's elsewhere", "https://github.com/strukturag/libheif"),
    ("libde265", "LGPL-3.0-or-later", "HEVC decoder for libheif; bundled on Windows, macOS and in the Flatpak", "https://github.com/strukturag/libde265"),
    ("libaom", "BSD-2-Clause", "AV1 decoder for libheif; bundled on Windows and macOS", "https://aomedia.googlesource.com/aom"),
    ("Microsoft Visual C++ runtime", "Microsoft Visual Studio license, distributable code", "MSVCP140.dll and VCRUNTIME140 DLLs that Apochromatic.exe and libheif load, bundled on Windows as Microsoft signs them", "https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files"),
    ("wl-clipboard", "GPL-3.0-or-later", "clipboard images on Wayland, run as a separate program; bundled in the Flatpak", "https://github.com/bugaevc/wl-clipboard"),
    ("stet start-up files", "MIT OR Apache-2.0", "the part of the PostScript interpreter written in PostScript, with changes marked in crates/apochromatic-pdf/resources/postscript", "https://github.com/AndyCappDev/stet"),
    ("Rough Notation", "MIT", "mark layout and animation adapted to native Rust and PDF ink", "https://github.com/rough-stuff/rough-notation/tree/668ba82ac89c903d6f59c9351b9b85855da9882c"),
    ("textglide", "MIT", "text selection in documents: reading order, math and outlines, adapted to native Rust", "https://github.com/exezbcz/textglide/tree/9086de814845a5b4fff572ef478fbbf4de22ad8a"),
    ("bat syntaxes and themes", "MIT, BSD, Apache-2.0 and others, one for each", "syntax definitions and color themes for code, through the two-face crate", "https://github.com/sharkdp/bat"),
    ("DCMTK data dictionary", "BSD-3-Clause", "names of DICOM elements, through the dicom-dictionary-std crate", "https://github.com/DCMTK/dcmtk"),
    ("Roboto Flex", "OFL-1.1", "interface font, and the website's", "https://github.com/googlefonts/roboto-flex"),
    ("Dancing Script", "OFL-1.1", "font for typed signatures", "https://github.com/googlefonts/DancingScript"),
    ("Patrick Hand", "OFL-1.1", "handwritten notes", "https://github.com/google/fonts/tree/main/ofl/patrickhand"),
    ("DM Serif Display", "OFL-1.1", "display typeface", "https://github.com/google/fonts/tree/main/ofl/dmserifdisplay"),
    ("Cantarell", "OFL-1.1", "window titles on Wayland where the system has no font for them, through the sctk-adwaita crate", "https://gitlab.gnome.org/GNOME/cantarell-fonts"),
    ("Fira Sans", "OFL-1.1", "comes with the source of iced_graphics; not built into the app", "https://github.com/mozilla/Fira"),
    ("scramble-ui", "MIT OR Apache-2.0", "local copy of the controls and desktop integration shared by Scramble Tools apps, drawn flat", "https://github.com/scrambletools/scramble-ui"),
    ("iced_widget", "MIT", "with right to left text input patches, from scramble-ui's vendor/", "https://github.com/iced-rs/iced"),
    ("iced_graphics", "MIT", "local copy with Scramble UI changes, and long texts shaped only near the view", "https://github.com/iced-rs/iced"),
    ("cosmic-text", "MIT OR Apache-2.0", "local copy that lists the installed fonts once text needs one, see vendor/PATCHES.md", "https://github.com/pop-os/cosmic-text"),
    ("iced_renderer", "MIT", "local copy that draws on the CPU until the graphics driver has loaded", "https://github.com/iced-rs/iced"),
    ("iced_tiny_skia", "MIT", "local copy with faster pictures and shadows kept to the part being drawn", "https://github.com/iced-rs/iced"),
    ("iced_wgpu", "MIT", "local copy with Scramble UI changes that uses less memory after pictures are uploaded", "https://github.com/iced-rs/iced"),
    ("winit", "Apache-2.0", "vendored with patches for the keyboard layout in use, the files macOS opens, drag and drop, cursors, the standard arrow where a hand is asked for, and sizes a window takes at once on Wayland, see vendor/PATCHES.md", "https://github.com/rust-windowing/winit"),
    ("smithay-clipboard", "MIT", "vendored with a drag and drop patch, see vendor/PATCHES.md", "https://github.com/Smithay/smithay-clipboard"),
    ("rustybuzz", "MIT", "local copy, kept up here since its authors stopped, that takes damaged fonts, see vendor/PATCHES.md", "https://github.com/harfbuzz/rustybuzz"),
    ("encoding", "MIT", "local copy, kept up here since its author stopped, without unsafe code, see vendor/PATCHES.md", "https://github.com/lifthrasiir/rust-encoding"),
]

# What MuPDF brings with it, for the features crates/apochromatic-pdf asks for.
# Its sources also hold MuJS, extract, Tesseract, Leptonica, zint,
# ZXing-C++, curl and freeglut. The features that use them are off, so they
# are not in Apochromatic, and neither are MuPDF's Noto and Han fonts.
# (name, license, use, address, its notices under mupdf-sys's mupdf/)
IN_MUPDF = [
    ("FreeType", "FTL OR GPL-2.0-or-later, used under the GPL", "font outlines", "https://freetype.org", ["thirdparty/freetype/LICENSE.TXT"]),
    ("HarfBuzz", "MIT-Modern-Variant", "text shaping in books and web pages", "https://harfbuzz.github.io", ["thirdparty/harfbuzz/COPYING"]),
    ("OpenJPEG", "BSD-2-Clause", "JPEG 2000 pictures", "https://www.openjpeg.org", ["thirdparty/openjpeg/LICENSE"]),
    ("jbig2dec", "AGPL-3.0-or-later", "JBIG2 pictures in scans", "https://jbig2dec.com", []),
    ("Little CMS", "MIT", "color profiles", "https://www.littlecms.com", ["thirdparty/lcms2/LICENSE"]),
    ("libjpeg", "IJG", "JPEG pictures in PDFs", "https://ijg.org", []),
    ("zlib", "Zlib", "compressed data", "https://zlib.net", ["thirdparty/zlib/LICENSE"]),
    ("Brotli", "MIT", "compressed data in newer PDFs and web fonts", "https://github.com/google/brotli", ["thirdparty/brotli/LICENSE"]),
    ("Gumbo", "Apache-2.0", "HTML parsing", "https://github.com/google/gumbo-parser", ["thirdparty/gumbo-parser/COPYING"]),
    ("URW++ base 35 fonts", "AGPL-3.0-or-later, as MuPDF distributes them", "stand-ins for the 14 standard PDF fonts", "https://github.com/ArtifexSoftware/urw-base35-fonts", []),
    ("Adobe CMap resources and Glyph List", "BSD-3-Clause", "character codes of East Asian fonts, and glyph names; also in the stet-fonts crate", "https://github.com/adobe-type-tools/cmap-resources", []),
    ("TeX hyphenation patterns", "one for each language", "where words divide in books and web pages, as MuPDF packs them", "https://github.com/hyphenation/tex-hyphen", []),
    ("UCDN", "ISC", "Unicode character data", "https://github.com/grigorig/ucdn", ["source/fitz/ucdn.c"]),
    ("Unicode bidirectional algorithm", "see the notice", "right to left text, from the reference implementation by Asmus Freytag", "https://www.unicode.org/reports/tr9/", ["source/fitz/bidi.c", "source/fitz/bidi-std.c"]),
    ("Grisu2", "MIT", "writing numbers, by Florian Loitsch", "https://mupdf.com", ["source/fitz/ftoa.c"]),
    ("XySSL AES", "BSD-3-Clause", "encrypted PDFs, by Christophe Devine", "https://mupdf.com", ["source/fitz/crypt-aes.c"]),
    ("Arcfour", "see the notice", "encrypted PDFs, by Kalle Kaukonen", "https://mupdf.com", ["source/fitz/crypt-arc4.c"]),
    ("MD5", "public domain", "encrypted PDFs, by Alexander Peslyak", "https://mupdf.com", ["source/fitz/crypt-md5.c"]),
    ("ICC profile header", "see the notice", "color profiles, by SunSoft", "https://www.color.org", ["source/fitz/icc34.h"]),
    ("Open Iconic", "MIT", "icons of notes in PDFs", "https://github.com/iconic/open-iconic", []),
    ("Jam", "MIT", "icons of notes in PDFs", "https://jam-icons.com", []),
    ("musl", "MIT", "comparing version numbers, from the C library", "https://musl.libc.org", []),
]

# Notices kept in this repository.
NOTICES = [
    ("libjpeg, and the IJG portions of jpeg-encoder", ["docs/licenses/jpeg-encoder-IJG.txt"]),
    ("libheif and libde265 (the LGPL-3.0 adds to the GPL-3.0, which is here too)", ["docs/licenses/LGPL-3.0.txt"]),
    ("wl-clipboard, FreeType, and the GPL-3.0 that the LGPL-3.0 adds to", ["docs/licenses/GPL-3.0.txt"]),
    ("libaom", ["docs/licenses/aom.txt", "docs/licenses/aom-PATENTS.txt"]),
    ("Rough Notation", ["crates/apochromatic/src/pdf/LICENSE-rough-notation.txt"]),
    ("textglide", ["crates/apochromatic-pdf/src/reading/LICENSE-textglide.txt"]),
    ("Roboto Flex", ["crates/apochromatic/assets/fonts/OFL.txt"]),
    ("Dancing Script", ["crates/apochromatic/assets/fonts/OFL-DancingScript.txt"]),
    ("Patrick Hand", ["crates/apochromatic/assets/fonts/OFL-PatrickHand.txt"]),
    ("DM Serif Display", ["crates/apochromatic/assets/OFL-DMSerifDisplay.txt"]),
]

# Fonts that carry their copyright inside the font file, under the same
# Open Font License as the ones above.
FONT_HOLDERS = [
    ("Cantarell", "Copyright (c) 2009-2011, Understanding Limited (dave@understandinglimited.com), Copyright (c) 2010-2011, Jakub Steiner (jimmac@gmail.com)."),
    ("Fira Sans", "Digitized data copyright 2012-2016, The Mozilla Foundation and Telefonica S.A."),
]

# Holders that no license text below names.
HOLDERS = [
    ("prev", "Copyright (c) Scramble Tools and contributors. The text of the AGPL-3.0 is in LICENSE."),
    ("MuPDF and jbig2dec", "Copyright (C) Artifex Software, Inc. The text of the AGPL-3.0 is in LICENSE."),
    ("mupdf and mupdf-sys crates", "Copyright (c) messense and contributors. The text of the AGPL-3.0 is in LICENSE."),
    ("URW++ base 35 fonts", "Copyright (URW)++ Design & Development"),
    ("FreeType", "Portions of this software are copyright (C) The FreeType Project (www.freetype.org). All rights reserved."),
    ("libjpeg", "This software is based in part on the work of the Independent JPEG Group. Copyright (C) 1991-2024, Thomas G. Lane, Guido Vollbeding."),
    ("libheif", "Copyright (c) 2017-2020 Struktur AG, Copyright (c) 2017-2026 Dirk Farin"),
    ("libde265", "Copyright (c) 2013-2014 Struktur AG, Copyright (c) 2013-2026 Dirk Farin"),
    ("wl-clipboard", "Copyright (c) Sergey Bugaev and contributors"),
    ("DCMTK data dictionary", "Copyright (C) 1994-2026, OFFIS e.V."),
]

MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""

# MIT-licensed parts whose notice comes without the text.
MIT_PARTS = [
    ("Rust standard library", "Copyright (c) The Rust Project contributors (https://thanks.rust-lang.org)"),
    ("Open Iconic, in MuPDF", "Copyright (c) 2014 Waybury"),
    ("Jam, in MuPDF", "Copyright (c) 2017 Michael Amprimo"),
    ("musl, in MuPDF", "Copyright (c) 2005-2020 Rich Felker, et al."),
]


def cargo(*arguments):
    return subprocess.check_output(["cargo", *arguments], cwd=ROOT).decode()


def dependencies():
    """Every package a release is built from but Apochromatic's own."""
    metadata = json.loads(cargo("metadata", "--format-version", "1", "--locked"))
    own = set(metadata["workspace_members"])
    packages = {
        (package["name"], package["version"]): package for package in metadata["packages"]
    }
    # What cargo tree names is what is built. The metadata also keeps
    # optional crates that no feature asks for. Build scripts and normal
    # dependencies end up in the binary or shape it; development
    # dependencies do not.
    built = set()
    for target in TARGETS:
        tree = cargo(
            "tree", "--locked", "-p", "apochromatic", "--edges", "normal,build",
            "--target", target, "--prefix", "none", "--format", "{p}",
        )
        for line in tree.splitlines():
            name, version = line.split()[:2]
            built.add((name, version.removeprefix("v")))
    return sorted(
        (packages[key] for key in built if packages[key]["id"] not in own),
        key=lambda package: (package["name"], package["version"]),
    )


def folder(package):
    return Path(package["manifest_path"]).parent


def people(package):
    """Whom the crate names as its authors, without their addresses."""
    names = []
    for author in package["authors"]:
        name = re.sub(r"<[^>]*>|\([^)]*@[^)]*\)|\S+@\S+", "", author)
        name = " ".join(name.split()).strip(" ,")
        if name and name not in names:
            names.append(name)
    return names


def link(package):
    address = package["repository"] or package["homepage"] or ""
    if not address.startswith("http"):
        return f"https://crates.io/crates/{package['name']}"
    return re.sub(r"\.git$", "", address).replace("http://github", "https://github")


# ---- Notices and license texts ----

NOTICE_FILE = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense|patents|ofl)", re.I)
HOLDER = re.compile(r"^\W*((portions |digitized data )?copyright\b|©|\(c\) (copyright|\d))", re.I)
# Lines before a license text that say nothing the text does not.
TITLE = re.compile(r"^\W*((the )?mit license( \(mit\))?|all rights reserved)?\W*$", re.I)
END = "END OF TERMS AND CONDITIONS"


def letters(text):
    return re.sub(r"[^a-z0-9]", "", text.lower())


def notice_files(package):
    if package["name"] == "mupdf-sys":
        return []  # Its parts are named one by one, in IN_MUPDF.
    found = [
        path
        for path in sorted(folder(package).iterdir())
        if path.is_file() and NOTICE_FILE.match(path.name) and path.suffix != ".rs"
    ]
    if " OR " in (package["license"] or ""):
        # The other license is the one taken.
        found = [path for path in found if "GPL" not in path.name.upper()]
    return found


class Texts:
    """License texts, each once, with what they cover and whose it is.
    Apochromatic's own is left out, for it stands in LICENSE."""

    def __init__(self):
        self.bodies = {}
        self.covers = defaultdict(lambda: defaultdict(list))
        self.ours = letters((ROOT / "LICENSE").read_text(encoding="utf-8"))

    def add(self, text, component, holder=""):
        lines = [line.rstrip() for line in text.lstrip("\ufeff").replace("\f", "\n").expandtabs().splitlines()]
        holders = []
        # The copyright lines at the top. Any further down stay in place.
        while lines and (TITLE.match(lines[0]) or HOLDER.match(lines[0])):
            if HOLDER.match(lines[0]):
                holders.append(lines[0].strip(" */#"))
            lines.pop(0)
        body = "\n".join(lines).strip("\n")
        # Copies of the Apache License differ in the line that shows how
        # to name the holder, which some fill in.
        terms, end, rest = body.partition(END)
        if end and "Apache License" in terms[:200]:
            named = [l.strip(" */#") for l in rest.splitlines() if HOLDER.match(l)]
            others = letters("\n".join(l for l in rest.splitlines() if not HOLDER.match(l)))
            if not others or (others.startswith("appendix") and others.endswith("limitationsunderthelicense")):
                holders += [l for l in named if not re.search(r"[\[{]|yyyy", l)]
                body = (terms + end).strip("\n")
        holder = "; ".join(dict.fromkeys(holders)) or holder
        key = letters(body)
        if not key or key == self.ours:
            return
        self.bodies.setdefault(key, body)
        if component not in self.covers[key][holder]:
            self.covers[key][holder].append(component)

    def write(self):
        out = []
        size = {key: sum(map(len, covered.values())) for key, covered in self.covers.items()}
        for number, key in enumerate(sorted(self.bodies, key=lambda key: (-size[key], key)), 1):
            out += ["=" * 78, f"{number}. For:", ""]
            for holder, covered in sorted(self.covers[key].items()):
                out.append(f"  {'; '.join(covered)}")
                if holder:
                    out.append(f"      {holder}")
            out += ["", self.bodies[key], ""]
        return out


def comments(path):
    """The notices at the top of a C file."""
    found = []
    source = path.read_text(encoding="utf-8", errors="replace")
    for comment in re.findall(r"/\*.*?\*/", source, re.S)[:4]:
        if re.search(r"copyright|written by|public domain", comment, re.I):
            found.append(re.sub(r"^\s*(/\*+|\*+/|\*)[ \t]?|\s*\*+/$", "", comment, flags=re.M))
    return "\n\n".join(found)


def highlighting(package):
    """The licenses of the syntaxes and themes in the two-face crate,
    which keeps them in a compressed list."""
    packed = (folder(package) / "generated" / "acknowledgements_full.bin").read_bytes()
    data, at = zlib.decompress(packed), 0

    def number(form):
        nonlocal at
        value = struct.unpack_from(form, data, at)[0]
        at += struct.calcsize(form)
        return value

    def text():
        nonlocal at
        length = number("<Q")
        at += length
        return data[at - length : at].decode()

    for _ in ("syntaxes", "themes"):
        for _ in range(number("<Q")):
            number("<I")  # Which license it is.
            body, path = text(), text()
            kind, _, name = path.replace("\\", "/").rpartition("/")[0].partition("/")
            yield f"{name.rpartition('/')[2]} {kind.replace('xes', 'x').removesuffix('s')}", body
    assert at == len(data), "two-face keeps its licenses in another form"


def licenses(crates):
    by_name = {package["name"]: package for package in crates}
    texts = Texts()
    for name, notice in MIT_PARTS:
        texts.add(MIT, name, notice)
    for name, sources in NOTICES:
        for source in sources:
            texts.add((ROOT / source).read_text(encoding="utf-8"), name)
    ofl = (ROOT / "crates/apochromatic/assets/fonts/OFL.txt").read_text(encoding="utf-8").partition("\n")[2]
    for name, notice in FONT_HOLDERS:
        texts.add(ofl, name, notice)
    mupdf = folder(by_name["mupdf-sys"]) / "mupdf"
    for name, _, _, _, sources in IN_MUPDF:
        for source in sources:
            path = mupdf / source
            code = path.suffix in (".c", ".h")
            text = comments(path) if code else path.read_text(encoding="utf-8", errors="replace")
            assert text.strip(), f"no notice in {source}"
            texts.add(text, f"{name}, in MuPDF")
    for path in sorted(folder(by_name["stet-fonts"]).glob("LICENSE-ADOBE-*")):
        texts.add(path.read_text(encoding="utf-8"), "Adobe CMap resources and Glyph List, in MuPDF")
    for name, body in highlighting(by_name["two-face"]):
        texts.add(body, f"{name}, in bat")

    # A crate without the text takes it from another of its project, or
    # names its authors above the standard text.
    by_project = defaultdict(list)
    standard = {"MIT": MIT}
    for package in crates:
        files = notice_files(package)
        if files:
            by_project[link(package).lower()] = by_project[link(package).lower()] or files
        if len(files) == 1 and re.fullmatch(r"[\w.-]+", package["license"] or ""):
            standard.setdefault(package["license"], files[0].read_text(encoding="utf-8"))
    without = []
    for package in crates:
        name = f"{package['name']} {package['version']}"
        files = notice_files(package) or by_project[link(package).lower()]
        for file in files:
            texts.add(file.read_text(encoding="utf-8", errors="replace"), name)
        # The Creative Commons dedication asks for no notice.
        if files or package["name"] == "mupdf-sys" or package["license"] == "CC0-1.0":
            continue
        choices = re.split(r" OR | AND |/", (package["license"] or "").strip("()"))
        choice = next((c for c in sorted(choices, key=lambda c: c != "MIT") if c in standard), None)
        if not choice:
            without.append(f"{name} ({package['license']})")
            continue
        text = "\n".join(l for l in standard[choice].splitlines() if not HOLDER.match(l))
        texts.add(text, name, f"Copyright (c) {', '.join(people(package)) or 'the authors of ' + package['name']}")
    if without:
        print("no license text found for: " + ", ".join(without))

    out = [
        "Copyright notices and license texts",
        "",
        "Apochromatic is licensed under the GNU Affero General Public License,",
        "version 3 or later: see LICENSE. It is built from the components below,",
        "each under its own license. THIRD-PARTY.md says what each one does. Each",
        "text stands here once, after the components it covers and whose copyright",
        "they are. Written by scripts/third-party.py from the components' sources.",
        "",
        "The source of a crate named here is at https://crates.io/crates/NAME/VERSION.",
        "The source of Apochromatic, with the changed copies it holds, is at",
        "https://github.com/ajhcs/Apochromatic.",
        "",
    ]
    for name, notice in HOLDERS:
        out += [f"{name}: {notice}", ""]
    return "\n".join(line.rstrip() for line in "\n".join(out + texts.write()).splitlines()) + "\n"


# ---- The lists ----


def components(crates):
    by_license = defaultdict(list)
    for package in crates:
        by_license[package["license"] or "see the crate"].append(
            f'{package["name"]} {package["version"]}'
        )
    lines = [
        "# Third-party components",
        "",
        "Apochromatic is licensed under the GNU Affero General Public License, version 3",
        "or later (see LICENSE). It is built from the components below, each",
        "under its own license. Their copyright notices and license texts are in",
        "[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), and the",
        "[credits](https://github.com/ajhcs/Apochromatic/blob/main/docs/CREDITS.md)",
        "say who made them. This file is generated by `scripts/third-party.py`.",
        "",
        "This software is based in part on the work of the Independent JPEG Group.",
        "Portions of this software are copyright The FreeType Project",
        "(www.freetype.org).",
        "",
        "## Bundled libraries, fonts and changed copies",
        "",
        "| Component | License | Use |",
        "|---|---|---|",
    ]
    lines += [f"| [{name}]({url}) | {license} | {use} |" for name, license, use, url in BUNDLED]
    lines += [
        "",
        "## Inside MuPDF",
        "",
        "Built with MuPDF, from its own sources.",
        "",
        "| Component | License | Use |",
        "|---|---|---|",
    ]
    lines += [f"| [{name}]({url}) | {license} | {use} |" for name, license, use, url, _ in IN_MUPDF]
    lines += [
        "",
        f"## Rust crates ({len(crates)})",
        "",
        "Every crate the releases for Windows, macOS and Linux are built from,",
        "grouped by license, as each crate declares it.",
        "",
    ]
    for license in sorted(by_license, key=lambda license: (-len(by_license[license]), license)):
        lines += [f"### {license}", "", ", ".join(by_license[license]), ""]
    return "\n".join(lines)


def grouped(crates):
    """One entry for each crate and license, with all its versions."""
    entries = {}
    for package in crates:
        key = (package["name"], package["license"] or "see the crate")
        entry = entries.setdefault(key, {"versions": [], "people": []})
        entry["versions"].append(package["version"])
        entry["link"] = link(package)
        entry["people"] += [name for name in people(package) if name not in entry["people"]]
    return [(name, license, entry) for (name, license), entry in entries.items()]


def fragment(crates):
    lines = ['<ul class="crates" translate="no">']
    for name, license, entry in grouped(crates):
        by = html.escape(" · ".join([*filter(None, [", ".join(entry["people"])]), license]))
        lines.append(
            f'<li><a href="{html.escape(entry["link"])}">{name}</a> '
            f'{", ".join(entry["versions"])}<br><small>{by}</small></li>'
        )
    return "\n".join([*lines, "</ul>", ""])


class Markdown(HTMLParser):
    """The credits page as Markdown. Knows the elements that page uses."""

    def __init__(self):
        super().__init__()
        self.out, self.text, self.links, self.row = [], "", [], []
        self.inside, self.skipping = False, False

    def handle_starttag(self, tag, attributes):
        if tag == "main":
            self.inside = True
        elif tag == "nav":
            self.skipping = True
        elif tag == "dl":
            self.out += ["| Project | How it helps | By and license |", "|---|---|---|"]
        elif tag == "a":
            self.links.append(dict(attributes)["href"])
            self.text += "["
        elif tag != "br":
            self.text = ""

    def handle_data(self, data):
        self.text += data

    def handle_comment(self, data):
        if data.strip() == "crates":
            self.out += ["CRATES", ""]

    def handle_endtag(self, tag):
        if tag == "a":
            address = self.links.pop()
            source = "https://github.com/ajhcs/Apochromatic/blob/main/"
            address = address.replace(source + "docs/", "").replace(source, "../")
            self.text += f"]({address})"
        elif tag == "main":
            self.inside = False
        elif tag == "nav":
            self.skipping = False
            return
        if not self.inside or self.skipping:
            return
        text = " ".join(self.text.split())
        if tag in ("h1", "h2", "h3"):
            self.out += ["#" * int(tag[1]) + " " + text, ""]
        elif tag == "p":
            self.out += [text, ""]
        elif tag == "li":
            self.out.append(f"- {text}")
        elif tag in ("dt", "dd"):
            self.row.append(text.replace("|", "\\|"))
        elif tag == "div" and self.row:
            self.out.append(f"| {' | '.join(self.row)} |")
            self.row = []
        elif tag in ("dl", "ul"):
            self.out.append("")


def credits(crates):
    page = Markdown()
    page.feed(PAGE.read_text(encoding="utf-8"))
    table = ["| Crate | Version | License | Authors it names |", "|---|---|---|---|"]
    for name, license, entry in grouped(crates):
        table.append(
            f"| [{name}]({entry['link']}) | {', '.join(entry['versions'])} "
            f"| {license} | {', '.join(entry['people'])} |"
        )
    note = (
        "<!-- Written by scripts/third-party.py from site/credits.html and\n"
        "     Cargo.lock. Edit the page and run the script. -->\n\n"
    )
    return note + "\n".join(page.out).replace("CRATES", "\n".join(table), 1).rstrip() + "\n"


def main():
    crates = dependencies()
    for path, write in [
        (COMPONENTS, components),
        (LICENSES, licenses),
        (CRATES, fragment),
        (CREDITS, credits),
    ]:
        text = write(crates)
        path.write_text(text, encoding="utf-8", newline="\n")
        print(f"wrote {path.relative_to(ROOT).as_posix()}: {len(text.encode()) // 1024} KB")
    print(f"{len(crates)} crates")


if __name__ == "__main__":
    main()
