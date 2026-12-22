"""Writes docs/THIRD-PARTY.md: the libraries and fonts built into Apochromatic,
with their licenses. Run from the repository root after changing
dependencies:

    python3 scripts/third-party.py
"""

import json
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "docs" / "THIRD-PARTY.md"

# What is built in but not a Rust crate, or whose crate carries C code
# with a license of its own.
BUNDLED = [
    ("Rough Notation", "MIT", "mark layout and animation adapted to native Rust and PDF ink", "https://github.com/rough-stuff/rough-notation/tree/668ba82ac89c903d6f59c9351b9b85855da9882c"),
    ("liquid-rust", "MIT OR Apache-2.0", "glass renderer adapted for iced and wgpu 27", "https://github.com/al1h3n/liquid-rust/tree/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4"),
    ("Patrick Hand", "OFL-1.1", "handwritten notes", "https://github.com/google/fonts/tree/main/ofl/patrickhand"),
    ("DM Serif Display", "OFL-1.1", "display typeface", "https://github.com/google/fonts/tree/main/ofl/dmserifdisplay"),
    ("MuPDF", "AGPL-3.0-or-later", "PDF engine, built from source through the mupdf crate", "https://mupdf.com"),
    ("libheif", "LGPL-3.0-or-later", "HEIC and AVIF decoding; bundled on Windows, macOS and in the Flatpak, the system's elsewhere", "https://github.com/strukturag/libheif"),
    ("libde265", "LGPL-3.0-or-later", "HEVC decoder for libheif; bundled on Windows, macOS and in the Flatpak", "https://github.com/strukturag/libde265"),
    ("libaom", "BSD-2-Clause", "AV1 decoder for libheif; bundled on Windows and macOS", "https://aomedia.googlesource.com/aom"),
    ("Microsoft Visual C++ runtime", "Microsoft Visual Studio license, distributable code", "MSVCP140.dll and VCRUNTIME140 DLLs that Apochromatic.exe and libheif load, bundled on Windows as Microsoft signs them", "https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files"),
    ("wl-clipboard", "GPL-3.0-or-later", "clipboard images on Wayland, run as a separate program; bundled in the Flatpak", "https://github.com/bugaevc/wl-clipboard"),
    ("stet start-up files", "MIT OR Apache-2.0", "the part of the PostScript interpreter written in PostScript, with changes marked in crates/prev-pdf/resources/postscript", "https://github.com/AndyCappDev/stet"),
    ("Roboto Flex", "OFL-1.1", "interface font", "https://github.com/googlefonts/roboto-flex"),
    ("Dancing Script", "OFL-1.1", "font for typed signatures", "https://github.com/googlefonts/DancingScript"),
    ("Material Symbols Rounded", "Apache-2.0", "icons", "https://github.com/google/material-design-icons"),
    ("smithay-clipboard", "MIT", "vendored with a drag and drop patch, see vendor/PATCHES.md", "https://github.com/Smithay/smithay-clipboard"),
    ("scramble-ui", "MIT OR Apache-2.0", "the Material Design 3 interface shared by Scramble Tools apps", "https://github.com/scrambletools/scramble-ui"),
    ("iced_widget", "MIT", "with right to left text input patches, from scramble-ui's vendor/", "https://github.com/iced-rs/iced"),
    ("iced_graphics", "MIT", "local copy with Scramble UI changes, and long texts shaped only near the view", "https://github.com/iced-rs/iced"),
    ("iced_renderer", "MIT", "local copy that draws on the CPU until the graphics driver has loaded", "https://github.com/iced-rs/iced"),
    ("iced_tiny_skia", "MIT", "local copy with faster pictures and shadows kept to the part being drawn", "https://github.com/iced-rs/iced"),
    ("iced_wgpu", "MIT", "local copy with Scramble UI changes and optional GPU surface copies for the toolbar", "https://github.com/iced-rs/iced"),
    ("winit", "Apache-2.0", "vendored with patches for the keyboard layout in use, the files macOS opens, drag and drop, cursors, the standard arrow where a hand is asked for, and sizes a window takes at once on Wayland, see vendor/PATCHES.md", "https://github.com/rust-windowing/winit"),
]

# Keep the full notices in this file so the portable ZIP and installer
# carry the same text as the source distribution.
NOTICES = [
    ("jpeg-encoder 0.7.1", "docs/licenses/jpeg-encoder-MIT.txt"),
    ("jpeg-encoder 0.7.1, IJG portions", "docs/licenses/jpeg-encoder-IJG.txt"),
    ("Rough Notation", "crates/prev/src/pdf/LICENSE-rough-notation.txt"),
    ("liquid-rust (MIT)", "vendor/liquid-rust/LICENSE-MIT"),
    ("liquid-rust (Apache-2.0)", "vendor/liquid-rust/LICENSE-APACHE"),
    ("iced_wgpu", "vendor/iced_wgpu/LICENSE"),
    ("iced_wgpu modifications", "vendor/iced_wgpu/LICENSE-SCRAMBLE-MIT"),
    ("iced_graphics", "vendor/iced_graphics/LICENSE"),
    ("iced_renderer", "vendor/iced_renderer/LICENSE"),
    ("iced_tiny_skia", "vendor/iced_tiny_skia/LICENSE"),
    ("Patrick Hand", "crates/prev/assets/fonts/OFL-PatrickHand.txt"),
    ("DM Serif Display", "crates/prev/assets/OFL-DMSerifDisplay.txt"),
    ("Roboto Flex", "crates/prev/assets/fonts/OFL.txt"),
    ("Dancing Script", "crates/prev/assets/fonts/OFL-DancingScript.txt"),
    ("Material Symbols Rounded", "crates/prev/assets/fonts/LICENSE-MaterialSymbols.txt"),
]


def dependencies():
    """Every package the Apochromatic binary is built from, but Apochromatic's own."""
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked"], cwd=ROOT
        )
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    root = next(id for id, package in packages.items() if package["name"] == "apochromatic")
    seen, stack = set(), [root]
    while stack:
        id = stack.pop()
        if id in seen:
            continue
        seen.add(id)
        for dep in nodes[id]["deps"]:
            # Build scripts and normal dependencies end up in the binary or
            # shape it; development dependencies do not.
            if any(kind["kind"] in (None, "build") for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    own = {"apochromatic", "prev-image", "prev-pdf", "prev-store"}
    return sorted(
        (packages[id] for id in seen if packages[id]["name"] not in own),
        key=lambda package: (package["name"], package["version"]),
    )


def main():
    crates = dependencies()
    by_license = defaultdict(list)
    for package in crates:
        license = package.get("license") or "see the crate"
        by_license[license].append(f'{package["name"]} {package["version"]}')
    lines = [
        "# Third-party components",
        "",
        "Apochromatic is licensed under the GNU Affero General Public License, version 3",
        "or later (see LICENSE). It is built from the components below, each",
        "under its own license. This file is generated by",
        "`scripts/third-party.py`.",
        "",
        "## Bundled libraries and fonts",
        "",
        "| Component | License | Use |",
        "|---|---|---|",
    ]
    for name, license, use, url in BUNDLED:
        lines.append(f"| [{name}]({url}) | {license} | {use} |")
    lines += [
        "",
        f"## Rust crates ({len(crates)})",
        "",
        "Grouped by license, as each crate declares it.",
        "",
    ]
    for license in sorted(by_license, key=lambda license: (-len(by_license[license]), license)):
        lines.append(f"### {license}")
        lines.append("")
        lines.append(", ".join(by_license[license]))
        lines.append("")
    lines += [
        "## Bundled notices",
        "",
        "This software is based in part on the work of the Independent JPEG Group.",
        "",
    ]
    for component, source in NOTICES:
        notice = (ROOT / source).read_text(encoding="utf-8").rstrip()
        lines += [f"### {component}", "", "```text"]
        lines.extend(line.rstrip() for line in notice.splitlines())
        lines += ["```", ""]
    OUTPUT.write_text("\n".join(lines), encoding="utf-8", newline="\n")
    print(f"wrote {OUTPUT.relative_to(ROOT)}: {len(crates)} crates")


if __name__ == "__main__":
    main()
