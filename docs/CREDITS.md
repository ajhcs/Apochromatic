<!-- Written by scripts/third-party.py from site/credits.html and
     Cargo.lock. Edit the page and run the script. -->

# Credits

Apochromatic stands on the work of many people. This page names them, says how we use what they made, and under which license.

## Where it began

Apochromatic began as a fork of [prev](https://github.com/scrambletools/prev) by Scramble Tools, and still builds on that work. We are grateful for it.

The PDF viewer, the drawing tools, form filling, page editing, photo editing, the Markdown view and the packages for each system all started in prev. So did the care for speed and for keeping files on your computer.

| Project | How it helps | By and license |
|---|---|---|
| [prev](https://github.com/scrambletools/prev) | The app Apochromatic grew from | Scramble Tools · AGPL-3.0-or-later |
| [scramble-ui](https://github.com/scrambletools/scramble-ui) | Buttons, menus and other controls, in a changed copy with our own look and icons | Scramble Tools · MIT or Apache-2.0 |

## The foundations

| Project | How it helps | By and license |
|---|---|---|
| [Rust](https://www.rust-lang.org) | The language the app is written in | The Rust Project · MIT or Apache-2.0 |
| [iced](https://iced.rs) | The interface. We use changed copies of some of its parts | Héctor Ramón Jiménez and contributors · MIT |
| [winit](https://github.com/rust-windowing/winit) | Windows, keyboard and pointer, in a changed copy | The winit contributors, Pierre Krieger · Apache-2.0 |
| [wgpu](https://wgpu.rs), [tiny-skia](https://github.com/linebender/tiny-skia) | Drawing on the graphics card, and without it | gfx-rs developers · MIT or Apache-2.0; Yevhenii Reizner · BSD-3-Clause |
| [cosmic-text](https://github.com/pop-os/cosmic-text), [rustybuzz](https://github.com/harfbuzz/rustybuzz) | Text in the interface, and text in Office files | Jeremy Soller, System76 · MIT or Apache-2.0; Caleb Maclennan, Laurenz Stampfl, Yevhenii Reizner, Khaled Hosny · MIT |
| [MuPDF](https://mupdf.com) | PDFs, books and web pages. It also draws the pages of the other documents | Artifex Software · AGPL-3.0-or-later |

## Documents

The readers for Word, PowerPoint, Excel, Pages, Keynote, Numbers and data files are our own, written in Rust for this app.

| Project | How it helps | By and license |
|---|---|---|
| [mupdf-rs](https://github.com/messense/mupdf-rs) | Lets Rust programs use MuPDF | messense · AGPL-3.0 |
| [stet](https://github.com/AndyCappDev/stet), [djvu-rs](https://github.com/matyushkin/djvu-rs) | PostScript files, and DjVu files | Scott Bowman · MIT or Apache-2.0; Lev Matyushkin · MIT |
| [hayro](https://github.com/LaurenzV/hayro) | Fax, JBIG2 and JPEG 2000 pictures in PostScript files | Laurenz Stampfl · MIT or Apache-2.0 |
| [roxmltree](https://github.com/RazrFalcon/roxmltree) | Reads the XML inside Office files | Yevhenii Reizner · MIT or Apache-2.0 |
| [zip](https://github.com/zip-rs/zip2), [flate2](https://github.com/rust-lang/flate2-rs), [miniz_oxide](https://github.com/Frommi/miniz_oxide), [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) | Open the compressed files that many formats are made of | Mathijs van de Nes, Marli Frost, Ryan Levick, Chris Hennick · MIT; Alex Crichton, Josh Triplett · MIT or Apache-2.0; Frommi, oyvindln, Rich Geldreich · MIT, Zlib or Apache-2.0; Trifecta Tech Foundation · Zlib |
| [ruzstd](https://github.com/KillingSpark/zstd-rs), [brotli-decompressor](https://github.com/dropbox/rust-brotli-decompressor) | Compressed columns in Parquet files | Moritz Borcherding · MIT; Daniel Reiter Horn, the Brotli Authors · BSD-3-Clause or MIT |
| [encoding](https://github.com/lifthrasiir/rust-encoding) | Text in older character sets | Kang Seonghoon · MIT |
| [unicode-bidi](https://github.com/servo/unicode-bidi), [unicode-linebreak](https://github.com/axelf4/unicode-linebreak), [unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) | Right to left text, and where lines and characters end | The Servo Project Developers · MIT or Apache-2.0; Axel Forsman · Apache-2.0; kwantam, Manish Goregaokar · MIT or Apache-2.0 |
| [pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark), [syntect](https://github.com/trishume/syntect) | Markdown, and the colors of code | Raph Levien, Marcus Klaas de Vries · MIT; Tristan Hume · MIT |
| [bat](https://github.com/sharkdp/bat), [two-face](https://github.com/CosmicHorrorDev/two-face) | The languages and themes that code is colored with | David Peter and the bat contributors · MIT or Apache-2.0; Cosmic · MIT or Apache-2.0. Each syntax and theme has a license of its own |
| [Rough Notation](https://roughnotation.com) | The hand-drawn marks, adapted to Rust | Preet Shihn · MIT |
| [textglide](https://github.com/exezbcz/textglide) | Selecting text in documents, adapted to Rust | Ondřej Pulc · MIT |

## Inside MuPDF

MuPDF is itself built on the work of others. These parts of it are in Apochromatic.

| Project | How it helps | By and license |
|---|---|---|
| [FreeType](https://freetype.org), [HarfBuzz](https://harfbuzz.github.io) | Font outlines, and the shaping of text | The FreeType Project · used under the GPL; The HarfBuzz authors · MIT |
| [OpenJPEG](https://www.openjpeg.org), [jbig2dec](https://jbig2dec.com), [libjpeg](https://ijg.org) | JPEG 2000, JBIG2 and JPEG pictures in PDFs | UCLouvain and contributors · BSD-2-Clause; Artifex Software · AGPL-3.0-or-later; Independent JPEG Group · IJG |
| [Little CMS](https://www.littlecms.com) | Color profiles | Marti Maria · MIT |
| [zlib](https://zlib.net), [Brotli](https://github.com/google/brotli) | Compressed data in PDFs and web fonts | Jean-loup Gailly, Mark Adler · Zlib; The Brotli Authors · MIT |
| [Gumbo](https://github.com/google/gumbo-parser) | Reads web pages | Google · Apache-2.0 |
| [URW++ base 35 fonts](https://github.com/ArtifexSoftware/urw-base35-fonts) | Stand-ins for the standard PDF fonts | (URW)++ Design & Development · AGPL-3.0-or-later |
| [CMap resources](https://github.com/adobe-type-tools/cmap-resources), [Glyph List](https://github.com/adobe-type-tools/agl-aglfn) | Character codes of East Asian fonts, and the names of letters | Adobe · BSD-3-Clause |
| [TeX hyphenation patterns](https://github.com/hyphenation/tex-hyphen) | Where words divide in books and web pages | Their authors in the TeX community · one license for each language |
| [UCDN](https://github.com/grigorig/ucdn), [UAX #9](https://www.unicode.org/reports/tr9/) | Unicode data, and the order of right to left text | Grigori Goronzy · ISC; Asmus Freytag, Rick McGowan · permissive |
| [Open Iconic](https://github.com/iconic/open-iconic), [Jam](https://jam-icons.com) | Icons of notes in PDFs | Waybury · MIT; Michael Amprimo · MIT |

Smaller pieces by Christophe Devine, Alexander Peslyak, Kalle Kaukonen, Florian Loitsch, SunSoft and the musl authors are listed with their notices in the [list of components](THIRD-PARTY.md).

## Photos and pictures

| Project | How it helps | By and license |
|---|---|---|
| [image](https://github.com/image-rs/image), [jxl-oxide](https://github.com/tirr-c/jxl-oxide) | Most image formats, and JPEG XL | The image-rs Developers · MIT or Apache-2.0; Wonwoo Choi · MIT or Apache-2.0 |
| [libheif](https://github.com/strukturag/libheif), [libde265](https://github.com/strukturag/libde265), [aom](https://aomedia.googlesource.com/aom) | HEIC and AVIF photos, through separate libraries | struktur AG, Dirk Farin · LGPL-3.0-or-later; Alliance for Open Media · BSD-2-Clause |
| [dav1d](https://code.videolan.org/videolan/dav1d) | AVIF photos in the Flatpak, from the system it runs on | VideoLAN and the dav1d authors · BSD-2-Clause |
| [rawler](https://github.com/dnglab/dnglab) | Camera RAW photos | Daniel Vogelbacher, Pedro Côrte-Real · LGPL-2.1 |
| [DICOM-rs](https://github.com/Enet4/dicom-rs) | Medical images | Eduardo Pinho, Peter Evers · MIT or Apache-2.0 |
| [DCMTK](https://github.com/DCMTK/dcmtk) | The names of the entries in medical images | OFFIS · BSD-3-Clause |
| [resvg](https://github.com/linebender/resvg), [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) | SVG drawings, and Mermaid diagrams | Yevhenii Reizner and the resvg authors · MIT or Apache-2.0; Jeremy Huang · MIT |
| [exrs](https://github.com/johannesvollmer/exrs), [qoi](https://github.com/aldanor/qoi-rust), [tiff](https://github.com/image-rs/image-tiff) | OpenEXR, QOI and TIFF pictures | Johannes Vollmer · BSD-3-Clause; Ivan Smirnov · MIT or Apache-2.0; The image-rs Developers · MIT |
| [zune-jpeg](https://github.com/etemesi254/zune-image), [jpeg-encoder](https://github.com/vstroebel/jpeg-encoder) | Read JPEG pictures, and write them | Caleb Etemesi · MIT, Apache-2.0 or Zlib; Volker Ströbel · MIT or Apache-2.0, and IJG |
| [moxcms](https://github.com/awxkee/moxcms) | Color profiles | Radzivon Bartoshyk · BSD-3-Clause or Apache-2.0 |
| [kamadak-exif](https://github.com/kamadak/exif-rs), [img-parts](https://github.com/paolobarbolini/img-parts) | Photo details, read and kept when saving | KAMADA Ken'ichi · BSD-2-Clause; Paolo Barbolini · MIT or Apache-2.0 |

## The desktop and languages

| Project | How it helps | By and license |
|---|---|---|
| [windows-rs](https://github.com/microsoft/windows-rs), [clipboard-win](https://github.com/DoumanAsh/clipboard-win) | Windows features, and its clipboard | Microsoft · MIT or Apache-2.0; Douman · BSL-1.0 |
| [objc2](https://github.com/madsmtm/objc2), [muda](https://github.com/tauri-apps/muda) | macOS features, and its menu bar | Mads Marquart and contributors · MIT; Tauri · MIT or Apache-2.0 |
| [smithay-clipboard](https://github.com/Smithay/smithay-clipboard) | The clipboard and drag and drop on Wayland, in a changed copy | Kirill Chibisov, Elinor Berger · MIT |
| [wayland-rs](https://github.com/Smithay/wayland-rs), [x11rb](https://github.com/psychon/x11rb) | Wayland and X11, the two kinds of Linux desktop | Elinor Berger, Kirill Chibisov · MIT; Uli Schlachter and contributors · MIT or Apache-2.0 |
| [sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita), [rfd](https://github.com/PolyMeilex/rfd) | Window frames on Wayland, and file dialogs on Windows and macOS | Poly · MIT |
| [ashpd](https://github.com/bilelmoussaoui/ashpd) | File dialogs, printing and settings on Linux | Bilal Elmoussaoui · MIT |
| [wl-clipboard](https://github.com/bugaevc/wl-clipboard) | Pictures on the clipboard on Wayland, as a separate program | Sergey Bugaev · GPL-3.0-or-later |
| [Fluent](https://projectfluent.org), [i18n-embed](https://github.com/kellpossible/cargo-i18n) | Translations | Mozilla and the Project Fluent contributors · MIT or Apache-2.0; Luke Frisken · MIT |
| [serde](https://serde.rs), [toml](https://github.com/toml-rs/toml) | Reads and writes the settings | Erick Tryzelaar, David Tolnay · MIT or Apache-2.0; the toml-rs contributors · MIT or Apache-2.0 |

## Fonts

| Project | How it helps | By and license |
|---|---|---|
| [Roboto Flex](https://github.com/googlefonts/roboto-flex) | The typeface of the app and of this website | Font Bureau, Google · OFL-1.1 |
| [Dancing Script](https://github.com/googlefonts/DancingScript) | Typed signatures | Pablo Impallari · OFL-1.1 |
| [Patrick Hand](https://github.com/google/fonts/tree/main/ofl/patrickhand) | Handwritten notes | Patrick Wagesreiter · OFL-1.1 |
| [DM Serif Display](https://github.com/googlefonts/dm-fonts) | Large titles | Colophon Foundry, Frank Grießhammer · OFL-1.1 |
| [Cantarell](https://gitlab.gnome.org/GNOME/cantarell-fonts) | Window titles on Wayland where the system has no font for them | Dave Crossland, Jakub Steiner · OFL-1.1 |

## Every Rust crate

Rust programs are built from packages called crates. These are all the ones in Apochromatic, for every system it runs on, with the people each one names as its authors.

| Crate | Version | License | Authors it names |
|---|---|---|---|
| [ab_glyph](https://github.com/alexheretic/ab-glyph) | 0.2.33 | Apache-2.0 | Alex Butler |
| [ab_glyph_rasterizer](https://github.com/alexheretic/ab-glyph) | 0.1.10 | Apache-2.0 | Alex Butler |
| [addr2line](https://github.com/gimli-rs/addr2line) | 0.25.1 | Apache-2.0 OR MIT |  |
| [adler2](https://github.com/oyvindln/adler2) | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | Jonas Schievink, oyvindln |
| [adler32](https://github.com/remram44/adler32-rs) | 1.2.0 | Zlib | Remi Rampin |
| [ahash](https://github.com/tkaitchuck/ahash) | 0.8.12 | MIT OR Apache-2.0 | Tom Kaitchuck |
| [aho-corasick](https://github.com/BurntSushi/aho-corasick) | 1.1.5 | Unlicense OR MIT | Andrew Gallant |
| [alloc-no-stdlib](https://github.com/dropbox/rust-alloc-no-stdlib) | 2.0.4 | BSD-3-Clause | Daniel Reiter Horn |
| [alloc-stdlib](https://github.com/dropbox/rust-alloc-no-stdlib) | 0.2.4 | BSD-3-Clause | Daniel Reiter Horn |
| [allocator-api2](https://github.com/zakarumych/allocator-api2) | 0.2.21 | MIT OR Apache-2.0 | Zakarum |
| [android-build](https://github.com/project-robius/android-build) | 0.1.4 | MIT | Kevin Boos, Robius Project Maintainers |
| [anyhow](https://github.com/dtolnay/anyhow) | 1.0.105 | MIT OR Apache-2.0 | David Tolnay |
| [arc-swap](https://github.com/vorner/arc-swap) | 1.9.2 | MIT OR Apache-2.0 | Michal 'vorner' Vaner |
| [arrayref](https://github.com/droundy/arrayref) | 0.3.9 | BSD-2-Clause | David Roundy |
| [arrayvec](https://github.com/bluss/arrayvec) | 0.7.8 | MIT OR Apache-2.0 | bluss |
| [as-raw-xcb-connection](https://github.com/psychon/as-raw-xcb-connection) | 1.0.1 | MIT OR Apache-2.0 |  |
| [ash](https://github.com/ash-rs/ash) | 0.38.0+1.3.281 | MIT OR Apache-2.0 | Maik Klein, Benjamin Saunders, Marijn Suijten |
| [ashpd](https://github.com/bilelmoussaoui/ashpd) | 0.13.13 | MIT | Bilal Elmoussaoui |
| [async-broadcast](https://github.com/smol-rs/async-broadcast) | 0.7.2 | MIT OR Apache-2.0 | Stjepan Glavina, Yoshua Wuyts, Zeeshan Ali Khan |
| [async-channel](https://github.com/smol-rs/async-channel) | 2.5.0 | Apache-2.0 OR MIT | Stjepan Glavina |
| [async-executor](https://github.com/smol-rs/async-executor) | 1.14.1 | Apache-2.0 OR MIT | Stjepan Glavina, John Nunley |
| [async-io](https://github.com/smol-rs/async-io) | 2.6.0 | Apache-2.0 OR MIT | Stjepan Glavina |
| [async-lock](https://github.com/smol-rs/async-lock) | 3.4.2 | Apache-2.0 OR MIT | Stjepan Glavina |
| [async-process](https://github.com/smol-rs/async-process) | 2.5.0 | Apache-2.0 OR MIT | Stjepan Glavina |
| [async-recursion](https://github.com/dcchut/async-recursion) | 1.1.1 | MIT OR Apache-2.0 | Robert Usher |
| [async-signal](https://github.com/smol-rs/async-signal) | 0.2.14 | Apache-2.0 OR MIT | John Nunley |
| [async-task](https://github.com/smol-rs/async-task) | 4.7.1 | Apache-2.0 OR MIT | Stjepan Glavina |
| [async-trait](https://github.com/dtolnay/async-trait) | 0.1.92 | MIT OR Apache-2.0 | David Tolnay |
| [atomic-waker](https://github.com/smol-rs/atomic-waker) | 1.1.2 | Apache-2.0 OR MIT | Stjepan Glavina, Contributors to futures-rs |
| [autocfg](https://github.com/cuviper/autocfg) | 1.5.1 | Apache-2.0 OR MIT | Josh Stone |
| [backtrace](https://github.com/rust-lang/backtrace-rs) | 0.3.76 | MIT OR Apache-2.0 | The Rust Project Developers |
| [base64](https://github.com/marshallpierce/rust-base64) | 0.22.1, 0.23.1 | MIT OR Apache-2.0 | Marshall Pierce |
| [basic-toml](https://github.com/dtolnay/basic-toml) | 0.1.10 | MIT OR Apache-2.0 | Alex Crichton, David Tolnay |
| [bincode](https://github.com/servo/bincode) | 1.3.3 | MIT | Ty Overby, Francesco Mazzoli, David Tolnay, Zoey Riordan |
| [bindgen](https://github.com/rust-lang/rust-bindgen) | 0.72.1 | BSD-3-Clause | Jyun-Yan You, Emilio Cobos Álvarez, Nick Fitzgerald, The Servo project developers |
| [bit-set](https://github.com/contain-rs/bit-set) | 0.8.0 | Apache-2.0 OR MIT | Alexis Beingessner |
| [bit-vec](https://github.com/contain-rs/bit-vec) | 0.8.0 | Apache-2.0 OR MIT | Alexis Beingessner |
| [bit_field](https://github.com/phil-opp/rust-bit-field) | 0.10.3 | Apache-2.0/MIT | Philipp Oppermann |
| [bitflags](https://github.com/bitflags/bitflags) | 1.3.2 | MIT/Apache-2.0 | The Rust Project Developers |
| [bitflags](https://github.com/bitflags/bitflags) | 2.13.2 | MIT OR Apache-2.0 | The Rust Project Developers |
| [bitstream-io](https://github.com/tuffy/bitstream-io) | 4.10.0 | MIT/Apache-2.0 | Brian Langenberger |
| [block](https://github.com/SSheldon/rust-block) | 0.1.6 | MIT | Steven Sheldon |
| [block-buffer](https://github.com/RustCrypto/utils) | 0.10.4, 0.12.1 | MIT OR Apache-2.0 | RustCrypto Developers |
| [block2](https://github.com/madsmtm/objc2) | 0.5.1, 0.6.2 | MIT | Steven Sheldon, Mads Marquart |
| [blocking](https://github.com/smol-rs/blocking) | 1.7.0 | Apache-2.0 OR MIT |  |
| [brotli-decompressor](https://github.com/dropbox/rust-brotli-decompressor) | 5.0.3 | BSD-3-Clause/MIT | Daniel Reiter Horn, The Brotli Authors |
| [bytemuck](https://github.com/Lokathor/bytemuck) | 1.25.2 | Zlib OR Apache-2.0 OR MIT | Lokathor |
| [bytemuck_derive](https://github.com/Lokathor/bytemuck) | 1.12.1 | Zlib OR Apache-2.0 OR MIT | Lokathor |
| [byteorder](https://github.com/BurntSushi/byteorder) | 1.5.0 | Unlicense OR MIT | Andrew Gallant |
| [byteorder-lite](https://github.com/image-rs/byteorder-lite) | 0.1.0 | Unlicense OR MIT |  |
| [byteordered](https://github.com/Enet4/byteordered) | 0.6.0 | MIT OR Apache-2.0 | Eduardo Pinho |
| [bytes](https://github.com/tokio-rs/bytes) | 1.12.1 | MIT | Carl Lerche, Sean McArthur |
| [calloop](https://github.com/Smithay/calloop) | 0.13.0, 0.14.4 | MIT | Elinor Berger |
| [calloop-wayland-source](https://github.com/smithay/calloop-wayland-source) | 0.3.0, 0.4.1 | MIT | Kirill Chibisov |
| [cc](https://github.com/rust-lang/cc-rs) | 1.5.1 | MIT OR Apache-2.0 |  |
| [cexpr](https://github.com/jethrogb/rust-cexpr) | 0.6.0 | Apache-2.0/MIT | Jethro Beekman |
| [cfg-if](https://github.com/rust-lang/cfg-if) | 1.0.5 | MIT OR Apache-2.0 | Alex Crichton |
| [cfg_aliases](https://github.com/katharostech/cfg_aliases) | 0.2.2 | MIT | Zicklag |
| [chrono](https://github.com/chronotope/chrono) | 0.4.45 | MIT OR Apache-2.0 |  |
| [clang-sys](https://github.com/KyleMayes/clang-sys) | 1.9.1 | Apache-2.0 | Kyle Mayes |
| [clipboard-win](https://github.com/DoumanAsh/clipboard-win) | 5.4.1 | BSL-1.0 | Douman |
| [clipboard_macos](https://github.com/hecrj/window_clipboard) | 0.1.1 | Apache-2.0 | Héctor Ramón Jiménez |
| [clipboard_wayland](https://github.com/hecrj/window_clipboard) | 0.2.2 | Apache-2.0 | Héctor Ramón Jiménez |
| [clipboard_x11](https://github.com/hecrj/window_clipboard) | 0.4.3 | MIT | Héctor Ramón Jiménez |
| [codespan-reporting](https://github.com/brendanzab/codespan) | 0.12.0 | Apache-2.0 | Brendan Zabarauskas |
| [color_quant](https://github.com/image-rs/color_quant) | 1.1.0 | MIT | nwin |
| [concurrent-queue](https://github.com/smol-rs/concurrent-queue) | 2.5.0 | Apache-2.0 OR MIT | Stjepan Glavina, Taiki Endo, John Nunley |
| [const-oid](https://github.com/RustCrypto/formats) | 0.10.2 | Apache-2.0 OR MIT | RustCrypto Developers |
| [constant_time_eq](https://codeberg.org/cesarb/constant_time_eq) | 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | Cesar Eduardo Barros |
| [core-foundation](https://github.com/servo/core-foundation-rs) | 0.10.1, 0.9.4 | MIT OR Apache-2.0 | The Servo Project Developers |
| [core-foundation-sys](https://github.com/servo/core-foundation-rs) | 0.8.7 | MIT OR Apache-2.0 | The Servo Project Developers |
| [core-graphics](https://github.com/servo/core-foundation-rs) | 0.23.2 | MIT OR Apache-2.0 | The Servo Project Developers |
| [core-graphics-types](https://github.com/servo/core-foundation-rs) | 0.1.3, 0.2.0 | MIT OR Apache-2.0 | The Servo Project Developers |
| [core_maths](https://github.com/robertbastian/core_maths) | 0.1.1 | MIT | Robert Bastian |
| [cosmic-text](https://github.com/pop-os/cosmic-text) | 0.15.0 | MIT OR Apache-2.0 | Jeremy Soller |
| [cpufeatures](https://github.com/RustCrypto/utils) | 0.2.17, 0.3.1 | MIT OR Apache-2.0 | RustCrypto Developers |
| [crc32fast](https://github.com/srijs/rust-crc32fast) | 1.5.2 | MIT OR Apache-2.0 | Sam Rijs, Alex Crichton |
| [crossbeam-channel](https://github.com/crossbeam-rs/crossbeam) | 0.5.17 | MIT OR Apache-2.0 |  |
| [crossbeam-deque](https://github.com/crossbeam-rs/crossbeam) | 0.8.8 | MIT OR Apache-2.0 |  |
| [crossbeam-epoch](https://github.com/crossbeam-rs/crossbeam) | 0.9.21 | MIT OR Apache-2.0 |  |
| [crossbeam-utils](https://github.com/crossbeam-rs/crossbeam) | 0.8.23 | MIT OR Apache-2.0 |  |
| [cryoglyph](https://github.com/iced-rs/cryoglyph) | 0.1.0 | MIT OR Apache-2.0 OR Zlib | Héctor Ramón Jiménez |
| [crypto-common](https://github.com/RustCrypto/traits) | 0.1.7, 0.2.2 | MIT OR Apache-2.0 | RustCrypto Developers |
| [ctor](https://github.com/mmastrac/rust-ctor) | 0.10.1 | Apache-2.0 OR MIT | Matt Mastracci |
| [cursor-icon](https://github.com/rust-windowing/cursor-icon) | 1.2.0 | MIT OR Apache-2.0 OR Zlib | Kirill Chibisov |
| [dary_heap](https://github.com/hanmertens/dary_heap) | 0.3.9 | MIT OR Apache-2.0 | Han Mertens |
| [data-url](https://github.com/servo/rust-url) | 0.3.2 | MIT OR Apache-2.0 | Simon Sapin |
| [deranged](https://github.com/jhpratt/deranged) | 0.5.8 | MIT OR Apache-2.0 | Jacob Pratt |
| [dicom-core](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [dicom-dictionary-std](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [dicom-encoding](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [dicom-object](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [dicom-parser](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [dicom-pixeldata](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho, Peter Evers |
| [dicom-transfer-syntax-registry](https://github.com/Enet4/dicom-rs) | 0.10.1 | MIT OR Apache-2.0 | Eduardo Pinho |
| [digest](https://github.com/RustCrypto/traits) | 0.10.7, 0.11.3 | MIT OR Apache-2.0 | RustCrypto Developers |
| [dispatch](https://github.com/SSheldon/rust-dispatch) | 0.2.0 | MIT | Steven Sheldon |
| [dispatch2](https://github.com/madsmtm/objc2) | 0.3.1 | Zlib OR Apache-2.0 OR MIT | Mads Marquart, Mary |
| [displaydoc](https://github.com/yaahc/displaydoc) | 0.2.7 | MIT OR Apache-2.0 | Jane Lusby |
| [djvu-bitmap](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-bzz](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-iff](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-iw44](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-jb2](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-pixmap](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-rs](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [djvu-zp](https://github.com/matyushkin/djvu-rs) | 1.0.0-rc.3 | MIT |  |
| [dlib](https://github.com/elinorbgr/dlib) | 0.5.2 | MIT | Elinor Berger |
| [doctest-file](https://codeberg.org/Goat7658/doctest-file) | 1.1.1 | 0BSD | Goat |
| [document-features](https://github.com/slint-ui/document-features) | 0.2.12 | MIT OR Apache-2.0 | Slint Developers |
| [downcast-rs](https://github.com/marcianx/downcast-rs) | 1.2.1 | MIT/Apache-2.0 | Ashish Myles, Runji Wang |
| [dpi](https://github.com/rust-windowing/winit) | 0.1.2 | Apache-2.0 AND MIT |  |
| [either](https://github.com/rayon-rs/either) | 1.18.0 | MIT OR Apache-2.0 |  |
| [encoding](https://github.com/lifthrasiir/rust-encoding) | 0.2.33 | MIT | Kang Seonghoon |
| [encoding-index-japanese](https://github.com/lifthrasiir/rust-encoding) | 1.20141219.5 | CC0-1.0 | Kang Seonghoon |
| [encoding-index-korean](https://github.com/lifthrasiir/rust-encoding) | 1.20141219.5 | CC0-1.0 | Kang Seonghoon |
| [encoding-index-simpchinese](https://github.com/lifthrasiir/rust-encoding) | 1.20141219.5 | CC0-1.0 | Kang Seonghoon |
| [encoding-index-singlebyte](https://github.com/lifthrasiir/rust-encoding) | 1.20141219.5 | CC0-1.0 | Kang Seonghoon |
| [encoding-index-tradchinese](https://github.com/lifthrasiir/rust-encoding) | 1.20141219.5 | CC0-1.0 | Kang Seonghoon |
| [encoding_index_tests](https://github.com/lifthrasiir/rust-encoding) | 0.1.4 | CC0-1.0 | Kang Seonghoon |
| [endi](https://github.com/zeenix/endi) | 1.1.1 | MIT | Zeeshan Ali Khan |
| [enumflags2](https://github.com/meithecatte/enumflags2) | 0.7.12 | MIT OR Apache-2.0 | maik klein, Maja Kądziołka |
| [enumflags2_derive](https://github.com/meithecatte/enumflags2) | 0.7.12 | MIT OR Apache-2.0 | maik klein, Maja Kądziołka |
| [enumn](https://github.com/dtolnay/enumn) | 0.1.14 | MIT OR Apache-2.0 | David Tolnay |
| [equivalent](https://github.com/indexmap-rs/equivalent) | 1.0.2 | Apache-2.0 OR MIT |  |
| [errno](https://github.com/lambda-fairy/rust-errno) | 0.3.14 | MIT OR Apache-2.0 | Chris Wong, Dan Gohman |
| [error-code](https://github.com/DoumanAsh/error-code) | 3.4.0 | BSL-1.0 | Douman |
| [etagere](https://github.com/nical/etagere) | 0.2.15 | MIT/Apache-2.0 | Nicolas Silva |
| [euclid](https://github.com/servo/euclid) | 0.22.14 | MIT OR Apache-2.0 | The Servo Project Developers |
| [event-listener](https://github.com/smol-rs/event-listener) | 5.4.2 | Apache-2.0 OR MIT | Stjepan Glavina, John Nunley |
| [event-listener-strategy](https://github.com/smol-rs/event-listener-strategy) | 0.5.4 | Apache-2.0 OR MIT | John Nunley |
| [exr](https://github.com/johannesvollmer/exrs) | 1.74.2 | BSD-3-Clause | johannesvollmer |
| [fancy-regex](https://github.com/fancy-regex/fancy-regex) | 0.16.2 | MIT | Raph Levien, Robin Stocker, Keith Hall |
| [fastrand](https://github.com/smol-rs/fastrand) | 2.5.0 | Apache-2.0 OR MIT | Stjepan Glavina |
| [fax](https://github.com/pdf-rs/fax) | 0.2.7 | MIT | Sebastian K |
| [fdeflate](https://github.com/image-rs/fdeflate) | 0.3.7 | MIT OR Apache-2.0 | The image-rs Developers |
| [fearless_simd](https://github.com/linebender/fearless_simd) | 1.4.0 | Apache-2.0 OR MIT | Raph Levien |
| [find-crate](https://github.com/taiki-e/find-crate) | 0.6.3 | Apache-2.0 OR MIT | Taiki Endo |
| [find-msvc-tools](https://github.com/rust-lang/cc-rs) | 0.1.14 | MIT OR Apache-2.0 |  |
| [flate2](https://github.com/rust-lang/flate2-rs) | 1.1.10 | MIT OR Apache-2.0 | Alex Crichton, Josh Triplett |
| [float-cmp](https://github.com/mikedilger/float-cmp) | 0.9.0 | MIT | Mike Dilger |
| [float_next_after](https://gitlab.com/bronsonbdevost/next_afterf) | 1.0.0 | MIT | Bronson Brown-deVost |
| [fluent](https://github.com/projectfluent/fluent-rs) | 0.17.0 | Apache-2.0 OR MIT | Caleb Maclennan, Bruce Mitchener, Zibi Braniecki, Staś Małolepszy |
| [fluent-bundle](https://github.com/projectfluent/fluent-rs) | 0.16.0 | Apache-2.0 OR MIT | Caleb Maclennan, Bruce Mitchener, Zibi Braniecki, Staś Małolepszy |
| [fluent-langneg](https://github.com/projectfluent/fluent-langneg-rs) | 0.13.1 | Apache-2.0 OR MIT | Zibi Braniecki |
| [fluent-syntax](https://github.com/projectfluent/fluent-rs) | 0.12.0 | Apache-2.0 OR MIT | Caleb Maclennan, Bruce Mitchener, Zibi Braniecki, Staś Małolepszy |
| [fnv](https://github.com/servo/rust-fnv) | 1.0.7 | Apache-2.0 / MIT | Alex Crichton |
| [foldhash](https://github.com/orlp/foldhash) | 0.1.5, 0.2.0 | Zlib | Orson Peters |
| [font-types](https://github.com/googlefonts/fontations) | 0.10.1, 0.12.5 | MIT OR Apache-2.0 |  |
| [fontconfig-parser](https://github.com/Riey/fontconfig-parser) | 0.5.8 | MIT |  |
| [fontdb](https://github.com/RazrFalcon/fontdb) | 0.23.0 | MIT | Yevhenii Reizner |
| [foreign-types](https://github.com/sfackler/foreign-types) | 0.5.0 | MIT/Apache-2.0 | Steven Fackler |
| [foreign-types-macros](https://github.com/sfackler/foreign-types) | 0.2.3 | MIT/Apache-2.0 | Steven Fackler |
| [foreign-types-shared](https://github.com/sfackler/foreign-types) | 0.3.1 | MIT/Apache-2.0 | Steven Fackler |
| [futures](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-channel](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-core](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-executor](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-io](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-lite](https://github.com/smol-rs/futures-lite) | 2.6.1 | Apache-2.0 OR MIT | Stjepan Glavina, Contributors to futures-rs |
| [futures-macro](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-sink](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-task](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [futures-util](https://github.com/rust-lang/futures-rs) | 0.3.34 | MIT OR Apache-2.0 |  |
| [generic-array](https://github.com/fizyk20/generic-array) | 0.14.7 | MIT | Bartłomiej Kamiński, Aaron Trent |
| [gethostname](https://codeberg.org/swsnr/gethostname.rs) | 1.1.0 | Apache-2.0 | Sebastian Wiesner |
| [getopts](https://github.com/rust-lang/getopts) | 0.2.24 | MIT OR Apache-2.0 | The Rust Project Developers |
| [getrandom](https://github.com/rust-random/getrandom) | 0.3.4, 0.4.3 | MIT OR Apache-2.0 | The Rand Project Developers |
| [gif](https://github.com/image-rs/image-gif) | 0.14.2 | MIT OR Apache-2.0 | The image-rs Developers |
| [gimli](https://github.com/gimli-rs/gimli) | 0.32.3 | MIT OR Apache-2.0 |  |
| [gl_generator](https://github.com/brendanzab/gl-rs/) | 0.14.0 | Apache-2.0 | Brendan Zabarauskas, Corey Richardson, Arseny Kapoulkine |
| [glam](https://github.com/bitshifter/glam-rs) | 0.25.0 | MIT OR Apache-2.0 | Cameron Hart |
| [glob](https://github.com/rust-lang/glob) | 0.3.4 | MIT OR Apache-2.0 | The Rust Project Developers |
| [glow](https://github.com/grovesNL/glow) | 0.16.0 | MIT OR Apache-2.0 OR Zlib | Joshua Groves, Dzmitry Malyshau |
| [glutin_wgl_sys](https://github.com/rust-windowing/glutin) | 0.6.1 | Apache-2.0 | Kirill Chibisov |
| [gpu-alloc](https://github.com/zakarumych/gpu-alloc) | 0.6.2 | MIT OR Apache-2.0 | Zakarum |
| [gpu-alloc-types](https://github.com/zakarumych/gpu-alloc) | 0.3.1 | MIT OR Apache-2.0 | Zakarum |
| [gpu-allocator](https://github.com/Traverse-Research/gpu-allocator) | 0.27.0 | MIT OR Apache-2.0 | Traverse Research |
| [gpu-descriptor](https://github.com/zakarumych/gpu-descriptor) | 0.3.2 | MIT OR Apache-2.0 | Zakarum |
| [gpu-descriptor-types](https://github.com/zakarumych/gpu-descriptor) | 0.2.0 | MIT OR Apache-2.0 | Zakarum |
| [guillotiere](https://github.com/nical/guillotiere) | 0.6.2 | MIT/Apache-2.0 | Nicolas Silva |
| [half](https://github.com/VoidStarKat/half-rs) | 2.7.1 | MIT OR Apache-2.0 | Kathryn Long |
| [harfrust](https://github.com/harfbuzz/harfrust) | 0.3.2 | MIT |  |
| [hashbrown](https://github.com/rust-lang/hashbrown) | 0.15.5, 0.16.1, 0.17.1 | MIT OR Apache-2.0 | Amanieu d'Antras |
| [hayro-ccitt](https://github.com/LaurenzV/hayro) | 0.4.0 | Apache-2.0 OR MIT | Laurenz Stampfl |
| [hayro-jbig2](https://github.com/LaurenzV/hayro) | 0.3.1 | Apache-2.0 OR MIT | Laurenz Stampfl |
| [hayro-jpeg2000](https://github.com/LaurenzV/hayro) | 0.4.1 | Apache-2.0 OR MIT | Laurenz Stampfl |
| [heck](https://github.com/withoutboats/heck) | 0.5.0 | MIT OR Apache-2.0 |  |
| [hex](https://github.com/KokaKiwi/rust-hex) | 0.4.3 | MIT OR Apache-2.0 | KokaKiwi |
| [hexf-parse](https://github.com/lifthrasiir/hexf) | 0.2.1 | CC0-1.0 | Kang Seonghoon |
| [hybrid-array](https://github.com/RustCrypto/hybrid-array) | 0.4.15 | MIT OR Apache-2.0 | RustCrypto Developers |
| [i18n-config](https://github.com/kellpossible/cargo-i18n/tree/master/i18n-config) | 0.4.8 | MIT | Luke Frisken |
| [i18n-embed](https://github.com/kellpossible/cargo-i18n/tree/master/i18n-embed) | 0.16.0 | MIT | Luke Frisken |
| [i18n-embed-fl](https://github.com/kellpossible/cargo-i18n/tree/master/i18n-embed-fl) | 0.10.1 | MIT | Luke Frisken |
| [i18n-embed-impl](https://github.com/kellpossible/cargo-i18n/tree/master/i18n-embed) | 0.8.4 | MIT | Luke Frisken |
| [iana-time-zone](https://github.com/strawlab/iana-time-zone) | 0.1.65 | MIT OR Apache-2.0 | Andrew Straw, René Kijewski, Ryan Lopopolo |
| [iced](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_core](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_debug](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_futures](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_graphics](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_highlighter](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_program](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_renderer](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_runtime](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_tiny_skia](https://github.com/iced-rs/iced) | 0.14.1 | MIT | Héctor Ramón Jiménez |
| [iced_wgpu](https://github.com/iced-rs/iced) | 0.14.0 | MIT | Héctor Ramón Jiménez |
| [iced_widget](https://github.com/iced-rs/iced) | 0.14.2 | MIT | Héctor Ramón Jiménez |
| [iced_winit](https://github.com/iced-rs/iced) | 0.14.1 | MIT | Héctor Ramón Jiménez |
| [image](https://github.com/image-rs/image) | 0.25.10 | MIT OR Apache-2.0 | The image-rs Developers |
| [image-webp](https://github.com/image-rs/image-webp) | 0.2.4 | MIT OR Apache-2.0 |  |
| [imagesize](https://github.com/Roughsketch/imagesize) | 0.14.0 | MIT | Maid Dog |
| [img-parts](https://github.com/paolobarbolini/img-parts) | 0.4.0 | MIT OR Apache-2.0 |  |
| [indexmap](https://github.com/indexmap-rs/indexmap) | 2.14.2 | Apache-2.0 OR MIT |  |
| [interprocess](https://github.com/kotauskas/interprocess) | 2.4.4 | 0BSD OR Apache-2.0 | Goat |
| [intl-memoizer](https://github.com/projectfluent/fluent-rs) | 0.5.3 | Apache-2.0 OR MIT | Caleb Maclennan, Bruce Mitchener, Zibi Braniecki, Staś Małolepszy |
| [intl_pluralrules](https://github.com/zbraniecki/pluralrules) | 7.0.2 | Apache-2.0/MIT | Kekoa Riggin, Zibi Braniecki |
| [itertools](https://github.com/rust-itertools/itertools) | 0.13.0, 0.14.0, 0.15.0 | MIT OR Apache-2.0 | bluss |
| [itoa](https://github.com/dtolnay/itoa) | 1.0.18 | MIT OR Apache-2.0 | David Tolnay |
| [jpeg-decoder](https://github.com/image-rs/jpeg-decoder) | 0.3.2 | MIT OR Apache-2.0 | The image-rs Developers |
| [jpeg-encoder](https://github.com/vstroebel/jpeg-encoder) | 0.7.1 | (MIT OR Apache-2.0) AND IJG | Volker Ströbel |
| [json5](https://github.com/callum-oakley/json5-rs) | 1.3.8 | MIT | Callum Oakley |
| [jxl-bitstream](https://github.com/tirr-c/jxl-oxide) | 1.1.0 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-coding](https://github.com/tirr-c/jxl-oxide) | 1.0.1 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-color](https://github.com/tirr-c/jxl-oxide) | 0.11.0 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-frame](https://github.com/tirr-c/jxl-oxide) | 0.13.3 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-grid](https://github.com/tirr-c/jxl-oxide) | 0.6.2 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-image](https://github.com/tirr-c/jxl-oxide) | 0.13.0 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-jbr](https://github.com/tirr-c/jxl-oxide) | 0.2.1 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-modular](https://github.com/tirr-c/jxl-oxide) | 0.11.3 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-oxide](https://github.com/tirr-c/jxl-oxide) | 0.12.6 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-oxide-common](https://github.com/tirr-c/jxl-oxide) | 1.0.0 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-render](https://github.com/tirr-c/jxl-oxide) | 0.12.4 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-threadpool](https://github.com/tirr-c/jxl-oxide) | 1.0.0 | MIT OR Apache-2.0 | Wonwoo Choi |
| [jxl-vardct](https://github.com/tirr-c/jxl-oxide) | 0.11.1 | MIT OR Apache-2.0 | Wonwoo Choi |
| [kamadak-exif](https://github.com/kamadak/exif-rs) | 0.6.1 | BSD-2-Clause | KAMADA Ken'ichi |
| [keyboard-types](https://github.com/rust-windowing/keyboard-types) | 0.8.3 | MIT OR Apache-2.0 | Pyfisch |
| [khronos-egl](https://github.com/timothee-haudebourg/khronos-egl) | 6.0.0 | MIT/Apache-2.0 | Timothée Haudebourg, Sean Kerr |
| [khronos_api](https://github.com/brendanzab/gl-rs/) | 3.1.0 | Apache-2.0 | Brendan Zabarauskas, Corey Richardson, Arseny Kapoulkine, Pierre Krieger |
| [kurbo](https://github.com/linebender/kurbo) | 0.10.4 | MIT OR Apache-2.0 | Raph Levien |
| [kurbo](https://github.com/linebender/kurbo) | 0.13.1 | Apache-2.0 OR MIT |  |
| [lazy_static](https://github.com/rust-lang-nursery/lazy-static.rs) | 1.5.0 | MIT OR Apache-2.0 | Marvin Löbel |
| [lebe](https://github.com/johannesvollmer/lebe) | 0.5.3 | BSD-3-Clause | johannesvollmer |
| [libc](https://github.com/rust-lang/libc) | 0.2.189 | MIT OR Apache-2.0 |  |
| [libflate](https://github.com/sile/libflate) | 2.3.2 | MIT |  |
| [libflate_lz77](https://github.com/sile/libflate) | 2.3.0 | MIT |  |
| [libloading](https://github.com/nagisa/rust_libloading/) | 0.8.9, 0.9.0 | ISC | Simonas Kazlauskas |
| [libm](https://github.com/rust-lang/compiler-builtins) | 0.2.16 | MIT | Alex Crichton, Amanieu d'Antras, Jorge Aparicio, Trevor Gross |
| [lilt](https://github.com/cyypherus/lilt) | 0.8.2 | MIT | cyypherus |
| [linebender_resource_handle](https://github.com/linebender/raw_resource_handle) | 0.1.1 | Apache-2.0 OR MIT |  |
| [linked-hash-map](https://github.com/contain-rs/linked-hash-map) | 0.5.6 | MIT/Apache-2.0 | Stepan Koltsov, Andrew Paseltiner |
| [linux-raw-sys](https://github.com/sunfishcode/linux-raw-sys) | 0.12.1, 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Dan Gohman |
| [litrs](https://github.com/LukasKalbertodt/litrs) | 1.0.0 | MIT OR Apache-2.0 | Lukas Kalbertodt |
| [lock_api](https://github.com/Amanieu/parking_lot) | 0.4.14 | MIT OR Apache-2.0 | Amanieu d'Antras |
| [log](https://github.com/rust-lang/log) | 0.4.34 | MIT OR Apache-2.0 | The Rust Project Developers |
| [lru](https://github.com/jeromefroe/lru-rs) | 0.16.4 | MIT | Jerome Froelich |
| [lyon](https://github.com/nical/lyon) | 1.0.19 | MIT OR Apache-2.0 | Nicolas Silva |
| [lyon_algorithms](https://github.com/nical/lyon) | 1.0.21 | MIT OR Apache-2.0 | Nicolas Silva |
| [lyon_geom](https://github.com/nical/lyon) | 1.0.19 | MIT OR Apache-2.0 | Nicolas Silva |
| [lyon_path](https://github.com/nical/lyon) | 1.0.19 | MIT OR Apache-2.0 | Nicolas Silva |
| [lyon_tessellation](https://github.com/nical/lyon) | 1.0.22 | MIT OR Apache-2.0 | Nicolas Silva |
| [malloc_buf](https://github.com/SSheldon/malloc_buf) | 0.0.6 | MIT | Steven Sheldon |
| [material-colors](https://github.com/Aiving/material-colors) | 0.4.2 | MIT OR Apache-2.0 |  |
| [md5](https://github.com/stainless-steel/md5) | 0.8.1 | Apache-2.0 OR MIT | Daniel McKenna, Ivan Ukhov, Kamal Ahmad, Konstantin Stepanov, Lukas Kalbertodt, Nathan Musoke, Scott Mabin, Tony Arcieri, Wim de With, Yosef Dinerstein |
| [memchr](https://github.com/BurntSushi/memchr) | 2.8.3 | Unlicense OR MIT | Andrew Gallant, bluss |
| [memmap2](https://github.com/RazrFalcon/memmap2-rs) | 0.9.11 | MIT OR Apache-2.0 | Dan Burkert, Yevhenii Reizner, The Contributors |
| [memory-stats](https://github.com/Arc-blroth/memory-stats) | 1.2.0 | MIT OR Apache-2.0 | Arc-blroth |
| [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) | 0.3.1 | MIT |  |
| [metal](https://github.com/gfx-rs/metal-rs) | 0.32.0 | MIT OR Apache-2.0 | gfx-rs developers |
| [mime](https://github.com/hyperium/mime) | 0.3.17 | MIT OR Apache-2.0 | Sean McArthur |
| [mime_guess](https://github.com/abonander/mime_guess) | 2.0.5 | MIT | Austin Bonander |
| [minimal-lexical](https://github.com/Alexhuszagh/minimal-lexical) | 0.2.1 | MIT/Apache-2.0 | Alex Huszagh |
| [miniz_oxide](https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide) | 0.8.9, 0.9.1 | MIT OR Zlib OR Apache-2.0 | Frommi, oyvindln, Rich Geldreich |
| [moxcms](https://github.com/awxkee/moxcms) | 0.8.1 | BSD-3-Clause OR Apache-2.0 | Radzivon Bartoshyk |
| [muda](https://github.com/tauri-apps/muda) | 0.20.0 | Apache-2.0 OR MIT |  |
| [multiversion](https://github.com/calebzulawski/multiversion) | 0.8.0 | MIT OR Apache-2.0 | Caleb Zulawski |
| [multiversion-macros](https://github.com/calebzulawski/multiversion) | 0.8.0 | MIT OR Apache-2.0 | Caleb Zulawski |
| [mundy](https://github.com/tautropfli/mundy) | 0.2.3 | Apache-2.0 |  |
| [mupdf](https://github.com/messense/mupdf-rs) | 0.8.0 | AGPL-3.0 |  |
| [mupdf-sys](https://github.com/messense/mupdf-rs) | 0.8.0 | AGPL-3.0 |  |
| [mutate_once](https://github.com/kamadak/mutate_once-rs) | 0.1.2 | BSD-2-Clause | KAMADA Ken'ichi |
| [naga](https://github.com/gfx-rs/wgpu) | 27.0.3 | MIT OR Apache-2.0 | gfx-rs developers |
| [nix](https://github.com/nix-rust/nix) | 0.32.0 | MIT |  |
| [no_std_io2](https://github.com/wcampbell0x2a/no-std-io2) | 0.9.4 | Apache-2.0 OR MIT |  |
| [nom](https://github.com/Geal/nom) | 7.1.3 | MIT |  |
| [num](https://github.com/rust-num/num) | 0.4.3 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-bigint](https://github.com/rust-num/num-bigint) | 0.4.8 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-complex](https://github.com/rust-num/num-complex) | 0.4.6 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-conv](https://github.com/jhpratt/num-conv) | 0.2.2 | MIT OR Apache-2.0 | Jacob Pratt |
| [num-integer](https://github.com/rust-num/num-integer) | 0.1.47 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-iter](https://github.com/rust-num/num-iter) | 0.1.46 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-rational](https://github.com/rust-num/num-rational) | 0.4.2 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num-traits](https://github.com/rust-num/num-traits) | 0.2.19 | MIT OR Apache-2.0 | The Rust Project Developers |
| [num_enum](https://github.com/illicitonion/num_enum) | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Daniel Wagner-Hall, Daniel Henry-Mantilla, Vincent Esche |
| [num_enum_derive](https://github.com/illicitonion/num_enum) | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | Daniel Wagner-Hall, Daniel Henry-Mantilla, Vincent Esche |
| [objc](https://github.com/SSheldon/rust-objc) | 0.2.7 | MIT | Steven Sheldon |
| [objc-sys](https://github.com/madsmtm/objc2) | 0.3.5 | MIT | Mads Marquart |
| [objc2](https://github.com/madsmtm/objc2) | 0.5.2, 0.6.4 | MIT | Steven Sheldon, Mads Marquart |
| [objc2-app-kit](https://github.com/madsmtm/objc2) | 0.2.2 | MIT |  |
| [objc2-app-kit](https://github.com/madsmtm/objc2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |  |
| [objc2-core-foundation](https://github.com/madsmtm/objc2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |  |
| [objc2-core-graphics](https://github.com/madsmtm/objc2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |  |
| [objc2-encode](https://github.com/madsmtm/objc2) | 4.1.0 | MIT | Mads Marquart |
| [objc2-foundation](https://github.com/madsmtm/objc2) | 0.2.2, 0.3.2 | MIT |  |
| [objc2-quartz-core](https://github.com/madsmtm/objc2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |  |
| [object](https://github.com/gimli-rs/object) | 0.37.3 | Apache-2.0 OR MIT |  |
| [once_cell](https://github.com/matklad/once_cell) | 1.21.4 | MIT OR Apache-2.0 | Aleksey Kladov |
| [ordered-float](https://github.com/reem/rust-ordered-float) | 5.4.0 | MIT | Jonathan Reem, Matt Brubeck |
| [ordered-stream](https://github.com/danieldg/ordered-stream) | 0.2.0 | MIT OR Apache-2.0 | Daniel De Graaf, Zeeshan Ali Khan |
| [owned_ttf_parser](https://github.com/alexheretic/owned-ttf-parser) | 0.25.3 | Apache-2.0 | Alex Butler |
| [parking](https://github.com/smol-rs/parking) | 2.2.1 | Apache-2.0 OR MIT | Stjepan Glavina, The Rust Project Developers |
| [parking_lot](https://github.com/Amanieu/parking_lot) | 0.12.5 | MIT OR Apache-2.0 | Amanieu d'Antras |
| [parking_lot_core](https://github.com/Amanieu/parking_lot) | 0.9.12 | MIT OR Apache-2.0 | Amanieu d'Antras |
| [paste](https://github.com/dtolnay/paste) | 1.0.15 | MIT OR Apache-2.0 | David Tolnay |
| [percent-encoding](https://github.com/servo/rust-url/) | 2.3.2 | MIT OR Apache-2.0 | The rust-url developers |
| [pico-args](https://github.com/RazrFalcon/pico-args) | 0.5.0 | MIT | Yevhenii Reizner |
| [pin-project-lite](https://github.com/taiki-e/pin-project-lite) | 0.2.19 | Apache-2.0 OR MIT |  |
| [piper](https://github.com/smol-rs/piper) | 0.2.5 | MIT OR Apache-2.0 | Stjepan Glavina, John Nunley |
| [pkg-config](https://github.com/rust-lang/pkg-config-rs) | 0.3.34 | MIT OR Apache-2.0 | Alex Crichton |
| [plist](https://github.com/ebarnard/rust-plist/) | 1.10.1 | MIT | Ed Barnard |
| [png](https://github.com/image-rs/image-png) | 0.17.16, 0.18.0 | MIT OR Apache-2.0 | The image-rs Developers |
| [polling](https://github.com/smol-rs/polling) | 3.11.0 | Apache-2.0 OR MIT | Stjepan Glavina, John Nunley |
| [polycool](https://github.com/linebender/kurbo) | 0.4.0 | MIT OR Apache-2.0 |  |
| [powerfmt](https://github.com/jhpratt/powerfmt) | 0.2.0 | MIT OR Apache-2.0 | Jacob Pratt |
| [presser](https://github.com/EmbarkStudios/presser) | 0.3.1 | MIT OR Apache-2.0 | Embark, Gray Olson |
| [proc-macro-crate](https://github.com/bkchr/proc-macro-crate) | 3.5.0 | MIT OR Apache-2.0 | Bastian Köcher |
| [proc-macro-error-attr3](https://github.com/gamma0987/proc-macro-error3) | 3.1.1 | MIT OR Apache-2.0 | CreepySkeleton, GnomedDev, gamma0987 |
| [proc-macro-error3](https://github.com/gamma0987/proc-macro-error3) | 3.1.1 | MIT OR Apache-2.0 | CreepySkeleton, GnomedDev, gamma0987 |
| [proc-macro2](https://github.com/dtolnay/proc-macro2) | 1.0.107 | MIT OR Apache-2.0 | David Tolnay, Alex Crichton |
| [profiling](https://github.com/aclysma/profiling) | 1.0.18 | MIT OR Apache-2.0 | Philip Degarmo |
| [pulldown-cmark](https://github.com/raphlinus/pulldown-cmark) | 0.12.2 | MIT | Raph Levien, Marcus Klaas de Vries |
| [pulldown-cmark-escape](https://github.com/raphlinus/pulldown-cmark) | 0.11.0 | MIT | Raph Levien, Marcus Klaas de Vries |
| [pulp](https://github.com/sarah-quinones/pulp/) | 0.22.3 | MIT | sarah quiñones |
| [pulp-wasm-simd-flag](https://github.com/sarah-quinones/pulp/) | 0.1.1 | MIT | sarah quiñones |
| [pxfm](https://github.com/awxkee/pxfm) | 0.1.30 | BSD-3-Clause OR Apache-2.0 | Radzivon Bartoshyk |
| [qoi](https://github.com/aldanor/qoi-rust) | 0.4.1 | MIT/Apache-2.0 | Ivan Smirnov |
| [quick-error](https://github.com/tailhook/quick-error) | 2.0.1 | MIT/Apache-2.0 | Paul Colomiets, Colin Kiegel |
| [quick-xml](https://github.com/tafia/quick-xml) | 0.41.0, 0.42.0 | MIT |  |
| [quote](https://github.com/dtolnay/quote) | 1.0.47 | MIT OR Apache-2.0 | David Tolnay |
| [range-alloc](https://github.com/gfx-rs/range-alloc) | 0.1.5 | MIT OR Apache-2.0 | the gfx-rs Developers |
| [rangemap](https://github.com/jeffparsons/rangemap) | 1.8.0 | MIT/Apache-2.0 | Jeff Parsons |
| [raw-cpuid](https://github.com/gz/rust-cpuid) | 11.6.0 | MIT | Gerd Zellweger |
| [raw-window-handle](https://github.com/rust-windowing/raw-window-handle) | 0.6.2 | MIT OR Apache-2.0 OR Zlib | Osspial |
| [rawler](https://github.com/dnglab/dnglab) | 0.8.0 | LGPL-2.1 | Daniel Vogelbacher, Pedro Côrte-Real |
| [rayon](https://github.com/rayon-rs/rayon) | 1.12.0 | MIT OR Apache-2.0 |  |
| [rayon-core](https://github.com/rayon-rs/rayon) | 1.13.0 | MIT OR Apache-2.0 |  |
| [read-fonts](https://github.com/googlefonts/fontations) | 0.35.0, 0.41.0 | MIT OR Apache-2.0 |  |
| [reborrow](https://github.com/sarah-ek/reborrow/) | 0.5.5 | MIT | sarah |
| [recvmsg](https://crates.io/crates/recvmsg) | 1.0.0 | 0BSD |  |
| [regex](https://github.com/rust-lang/regex) | 1.13.1 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant |
| [regex-automata](https://github.com/rust-lang/regex) | 0.4.18 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant |
| [regex-syntax](https://github.com/rust-lang/regex) | 0.8.11 | MIT OR Apache-2.0 | The Rust Project Developers, Andrew Gallant |
| [renderdoc-sys](https://github.com/ebkalderon/renderdoc-rs) | 1.1.0 | MIT OR Apache-2.0 | Eyal Kalderon |
| [resvg](https://github.com/linebender/resvg) | 0.46.0 | Apache-2.0 OR MIT |  |
| [rfd](https://github.com/PolyMeilex/rfd) | 0.15.4 | MIT | Poly |
| [rgb](https://github.com/kornelski/rust-rgb) | 0.8.53 | MIT | Kornel Lesiński, James Forster |
| [rle-decode-fast](https://github.com/WanzenBug/rle-decode-helper) | 1.0.3 | MIT OR Apache-2.0 | Moritz Wanzenböck |
| [roxmltree](https://github.com/RazrFalcon/roxmltree) | 0.20.0, 0.21.1 | MIT OR Apache-2.0 | Yevhenii Reizner |
| [rust-embed](https://pyrossh.dev/repos/rust-embed) | 8.12.0 | MIT | pyrossh |
| [rust-embed-impl](https://pyrossh.dev/repos/rust-embed) | 8.12.0 | MIT | pyrossh |
| [rust-embed-utils](https://pyrossh.dev/repos/rust-embed) | 8.12.0 | MIT | pyrossh |
| [rustc-demangle](https://github.com/rust-lang/rustc-demangle) | 0.1.28 | MIT/Apache-2.0 | Alex Crichton |
| [rustc-hash](https://github.com/rust-lang-nursery/rustc-hash) | 1.1.0 | Apache-2.0/MIT | The Rust Project Developers |
| [rustc-hash](https://github.com/rust-lang/rustc-hash) | 2.1.3 | Apache-2.0 OR MIT | The Rust Project Developers |
| [rustc_version](https://github.com/djc/rustc-version-rs) | 0.4.1 | MIT OR Apache-2.0 |  |
| [rustix](https://github.com/bytecodealliance/rustix) | 0.38.44, 1.1.5 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | Dan Gohman, Jakub Konka |
| [rustversion](https://github.com/dtolnay/rustversion) | 1.0.23 | MIT OR Apache-2.0 | David Tolnay |
| [rustybuzz](https://github.com/harfbuzz/rustybuzz) | 0.20.1 | MIT | Caleb Maclennan, Laurenz Stampfl, Yevhenii Reizner, خالد حسني (Khaled Hosny) |
| [ruzstd](https://github.com/KillingSpark/zstd-rs) | 0.9.1 | MIT | Moritz Borcherding |
| [safe-transmute](https://github.com/nabijaczleweli/safe-transmute-rs) | 0.11.3 | MIT | наб, Eduardo Pinho, Lukas Kalbertodt, Philipp Tessenow, Marijn Suijten |
| [same-file](https://github.com/BurntSushi/same-file) | 1.0.6 | Unlicense/MIT | Andrew Gallant |
| [scoped-tls](https://github.com/alexcrichton/scoped-tls) | 1.0.1 | MIT/Apache-2.0 | Alex Crichton |
| [scopeguard](https://github.com/bluss/scopeguard) | 1.2.0 | MIT OR Apache-2.0 | bluss |
| [scramble-ui](https://github.com/scrambletools/scramble-ui) | 0.1.0 | MIT OR Apache-2.0 |  |
| [sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita) | 0.10.1 | MIT | Poly |
| [self_cell](https://github.com/Voultapher/self_cell) | 1.3.0 | Apache-2.0 OR GPL-2.0-only | Lukas Bergdoll |
| [semver](https://github.com/dtolnay/semver) | 1.0.28 | MIT OR Apache-2.0 | David Tolnay |
| [serde](https://github.com/serde-rs/serde) | 1.0.230 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| [serde_core](https://github.com/serde-rs/serde) | 1.0.230 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| [serde_derive](https://github.com/serde-rs/serde) | 1.0.230 | MIT OR Apache-2.0 | Erick Tryzelaar, David Tolnay |
| [serde_json](https://github.com/serde-rs/json) | 1.0.157 | MIT OR Apache-2.0 |  |
| [serde_repr](https://github.com/dtolnay/serde-repr) | 0.1.21 | MIT OR Apache-2.0 | David Tolnay |
| [serde_spanned](https://github.com/toml-rs/toml) | 0.6.9, 1.1.1 | MIT OR Apache-2.0 |  |
| [sha2](https://github.com/RustCrypto/hashes) | 0.10.9, 0.11.0 | MIT OR Apache-2.0 | RustCrypto Developers |
| [shlex](https://github.com/comex/rust-shlex) | 1.3.0, 2.0.1 | MIT OR Apache-2.0 | comex, Fenhl, Adrian Taylor, Alex Touchet, Daniel Parks, Garrett Berg |
| [signal-hook-registry](https://github.com/vorner/signal-hook) | 1.4.8 | MIT OR Apache-2.0 | Michal 'vorner' Vaner, Masaki Hara |
| [simd-adler32](https://github.com/mcountryman/simd-adler32) | 0.3.10 | MIT | Marvin Countryman |
| [simplecss](https://github.com/linebender/simplecss) | 0.2.2 | Apache-2.0 OR MIT |  |
| [siphasher](https://github.com/jedisct1/rust-siphash) | 1.0.4 | MIT OR Apache-2.0 | Frank Denis |
| [skrifa](https://github.com/googlefonts/fontations) | 0.37.0, 0.44.0 | MIT OR Apache-2.0 |  |
| [slab](https://github.com/tokio-rs/slab) | 0.4.12 | MIT | Carl Lerche |
| [slotmap](https://github.com/orlp/slotmap) | 1.1.1 | Zlib | Orson Peters |
| [smallvec](https://github.com/servo/rust-smallvec) | 1.16.2 | MIT OR Apache-2.0 | The Servo Project Developers |
| [smithay-client-toolkit](https://github.com/smithay/client-toolkit) | 0.19.2, 0.20.0 | MIT | Elinor Berger, i509VCB, Ashley Wulber |
| [smithay-clipboard](https://github.com/smithay/smithay-clipboard) | 0.7.3 | MIT | Kirill Chibisov, Elinor Berger |
| [smol_str](https://github.com/rust-analyzer/smol_str) | 0.2.2 | MIT OR Apache-2.0 | Aleksey Kladov |
| [snafu](https://github.com/shepmaster/snafu) | 0.9.2 | MIT OR Apache-2.0 | Jake Goulding |
| [snafu-derive](https://github.com/shepmaster/snafu) | 0.9.2 | MIT OR Apache-2.0 | Jake Goulding |
| [softbuffer](https://github.com/rust-windowing/softbuffer) | 0.4.8 | MIT OR Apache-2.0 |  |
| [spirv](https://github.com/gfx-rs/rspirv) | 0.3.0+sdk-1.3.268.0 | Apache-2.0 | Lei Zhang |
| [static_assertions](https://github.com/nvzqz/static-assertions-rs) | 1.1.0 | MIT OR Apache-2.0 | Nikolai Vazquez |
| [stet-core](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [stet-engine](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [stet-fonts](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [stet-graphics](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [stet-ops](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [stet-pdf](https://github.com/AndyCappDev/stet) | 0.13.0 | Apache-2.0 OR MIT | Scott Bowman |
| [strict-num](https://github.com/RazrFalcon/strict-num) | 0.1.1 | MIT | Yevhenii Reizner |
| [strsim](https://github.com/rapidfuzz/strsim-rs) | 0.11.1 | MIT | Danny Guo, maxbachmann |
| [svg_fmt](https://github.com/nical/rust_debug) | 0.4.5 | MIT/Apache-2.0 | Nicolas Silva |
| [svgtypes](https://github.com/linebender/svgtypes) | 0.16.1 | Apache-2.0 OR MIT |  |
| [swash](https://github.com/dfrg/swash) | 0.2.10 | Apache-2.0 OR MIT | Chad Brokaw |
| [syn](https://github.com/dtolnay/syn) | 2.0.119, 3.0.6 | MIT OR Apache-2.0 | David Tolnay |
| [syntect](https://github.com/trishume/syntect) | 5.3.0 | MIT | Tristan Hume |
| [sys-locale](https://github.com/1Password/sys-locale) | 0.3.2 | MIT OR Apache-2.0 | 1Password |
| [target-features](https://github.com/calebzulawski/target-features) | 0.1.6 | MIT OR Apache-2.0 | Caleb Zulawski |
| [tempfile](https://github.com/Stebalien/tempfile) | 3.27.0 | MIT OR Apache-2.0 | Steven Allen, The Rust Project Developers, Ashley Mannix, Jason White |
| [thiserror](https://github.com/dtolnay/thiserror) | 1.0.69, 2.0.21 | MIT OR Apache-2.0 | David Tolnay |
| [thiserror-impl](https://github.com/dtolnay/thiserror) | 1.0.69, 2.0.21 | MIT OR Apache-2.0 | David Tolnay |
| [tiff](https://github.com/image-rs/image-tiff) | 0.11.3 | MIT | The image-rs Developers |
| [time](https://github.com/time-rs/time) | 0.3.55 | MIT OR Apache-2.0 | Jacob Pratt, Time contributors |
| [time-core](https://github.com/time-rs/time) | 0.1.9 | MIT OR Apache-2.0 | Jacob Pratt, Time contributors |
| [tiny-skia](https://github.com/RazrFalcon/tiny-skia) | 0.11.4 | BSD-3-Clause | Yevhenii Reizner |
| [tiny-skia-path](https://github.com/RazrFalcon/tiny-skia/tree/master/path) | 0.11.4 | BSD-3-Clause | Yevhenii Reizner |
| [tiny-xlib](https://github.com/rust-windowing/tiny-xlib) | 0.2.5 | MIT OR Apache-2.0 OR Zlib | John Nunley |
| [tinystr](https://github.com/unicode-org/icu4x) | 0.8.4 | Unicode-3.0 | The ICU4X Project Developers |
| [tinyvec](https://github.com/Lokathor/tinyvec) | 1.13.3 | Zlib OR Apache-2.0 OR MIT | Lokathor |
| [toml](https://github.com/toml-rs/toml) | 0.5.11 | MIT/Apache-2.0 | Alex Crichton |
| [toml](https://github.com/toml-rs/toml) | 0.8.23, 1.1.6+spec-1.1.0 | MIT OR Apache-2.0 |  |
| [toml_datetime](https://github.com/toml-rs/toml) | 0.6.11, 1.1.1+spec-1.1.0 | MIT OR Apache-2.0 |  |
| [toml_edit](https://github.com/toml-rs/toml) | 0.22.27, 0.25.15+spec-1.1.0 | MIT OR Apache-2.0 |  |
| [toml_parser](https://github.com/toml-rs/toml) | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |  |
| [toml_write](https://github.com/toml-rs/toml) | 0.1.2 | MIT OR Apache-2.0 |  |
| [toml_writer](https://github.com/toml-rs/toml) | 1.1.2+spec-1.1.0 | MIT OR Apache-2.0 |  |
| [tracing](https://github.com/tokio-rs/tracing) | 0.1.44 | MIT | Eliza Weisman, Tokio Contributors |
| [tracing-attributes](https://github.com/tokio-rs/tracing) | 0.1.31 | MIT | Tokio Contributors, Eliza Weisman, David Barsky |
| [tracing-core](https://github.com/tokio-rs/tracing) | 0.1.36 | MIT | Tokio Contributors |
| [ttf-parser](https://github.com/harfbuzz/ttf-parser) | 0.25.1 | MIT OR Apache-2.0 | Caleb Maclennan, Laurenz Stampfl, Yevhenii Reizner, خالد حسني (Khaled Hosny) |
| [two-face](https://github.com/CosmicHorrorDev/two-face) | 0.4.5 | MIT OR Apache-2.0 |  |
| [type-map](https://github.com/kardeiz/type-map) | 0.5.1 | MIT/Apache-2.0 | Jacob Brown |
| [typed-path](https://github.com/chipsenkbeil/typed-path) | 0.13.0 | MIT OR Apache-2.0 | Chip Senkbeil |
| [typenum](https://github.com/paholg/typenum) | 1.20.1 | MIT OR Apache-2.0 |  |
| [ucd-trie](https://github.com/BurntSushi/ucd-generate) | 0.1.8 | MIT OR Apache-2.0 | Andrew Gallant |
| [unic-langid](https://github.com/zbraniecki/unic-locale) | 0.9.6 | MIT OR Apache-2.0 | Zibi Braniecki |
| [unic-langid-impl](https://github.com/zbraniecki/unic-locale) | 0.9.6 | MIT OR Apache-2.0 | Zibi Braniecki |
| [unicase](https://github.com/seanmonstar/unicase) | 2.8.1 | MIT OR Apache-2.0 | Sean McArthur |
| [unicode-bidi](https://github.com/servo/unicode-bidi) | 0.3.18 | MIT OR Apache-2.0 | The Servo Project Developers |
| [unicode-bidi-mirroring](https://github.com/RazrFalcon/unicode-bidi-mirroring) | 0.4.0 | MIT/Apache-2.0 | Yevhenii Reizner |
| [unicode-ccc](https://github.com/RazrFalcon/unicode-ccc) | 0.4.0 | MIT/Apache-2.0 | Yevhenii Reizner |
| [unicode-ident](https://github.com/dtolnay/unicode-ident) | 1.0.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | David Tolnay |
| [unicode-linebreak](https://github.com/axelf4/unicode-linebreak) | 0.1.5 | Apache-2.0 | Axel Forsman |
| [unicode-properties](https://github.com/unicode-rs/unicode-properties) | 0.1.4 | MIT/Apache-2.0 | Charles Lew, Manish Goregaokar |
| [unicode-script](https://github.com/unicode-rs/unicode-script) | 0.5.8 | MIT OR Apache-2.0 | Manish Goregaokar |
| [unicode-segmentation](https://github.com/unicode-rs/unicode-segmentation) | 1.13.3 | MIT OR Apache-2.0 | kwantam, Manish Goregaokar |
| [unicode-vo](https://github.com/RazrFalcon/unicode-vo) | 0.1.0 | MIT/Apache-2.0 | Evgeniy Reizner |
| [unicode-width](https://github.com/unicode-rs/unicode-width) | 0.2.2 | MIT OR Apache-2.0 | kwantam, Manish Goregaokar |
| [usvg](https://github.com/linebender/resvg) | 0.46.0 | Apache-2.0 OR MIT |  |
| [uuid](https://github.com/uuid-rs/uuid) | 1.26.1 | Apache-2.0 OR MIT | Ashley, Dylan, Hunar Roop |
| [version_check](https://github.com/SergioBenitez/version_check) | 0.9.5 | MIT/Apache-2.0 | Sergio Benitez |
| [walkdir](https://github.com/BurntSushi/walkdir) | 2.5.0 | Unlicense/MIT | Andrew Gallant |
| [wayland-backend](https://github.com/smithay/wayland-rs) | 0.3.12 | MIT | Elinor Berger |
| [wayland-client](https://github.com/smithay/wayland-rs) | 0.31.12 | MIT | Elinor Berger |
| [wayland-csd-frame](https://github.com/rust-windowing/wayland-csd-frame) | 0.3.0 | MIT | Kirill Chibisov |
| [wayland-cursor](https://github.com/smithay/wayland-rs) | 0.31.12 | MIT | Elinor Berger |
| [wayland-protocols](https://github.com/smithay/wayland-rs) | 0.32.10 | MIT | Elinor Berger |
| [wayland-protocols-experimental](https://github.com/smithay/wayland-rs) | 20250721.0.1 | MIT | Elinor Berger |
| [wayland-protocols-misc](https://github.com/smithay/wayland-rs) | 0.3.10 | MIT | Elinor Berger |
| [wayland-protocols-plasma](https://github.com/smithay/wayland-rs) | 0.3.10 | MIT | Elinor Berger |
| [wayland-protocols-wlr](https://github.com/smithay/wayland-rs) | 0.3.10 | MIT | Elinor Berger |
| [wayland-scanner](https://github.com/smithay/wayland-rs) | 0.31.11 | MIT | Elinor Berger |
| [wayland-sys](https://github.com/smithay/wayland-rs) | 0.31.8 | MIT | Elinor Berger |
| [web-time](https://github.com/daxpedda/web-time) | 1.1.0 | MIT OR Apache-2.0 |  |
| [weezl](https://github.com/image-rs/weezl) | 0.1.12 | MIT OR Apache-2.0 | The image-rs Developers |
| [wgpu](https://github.com/gfx-rs/wgpu) | 27.0.1 | MIT OR Apache-2.0 | gfx-rs developers |
| [wgpu-core](https://github.com/gfx-rs/wgpu) | 27.0.3 | MIT OR Apache-2.0 | gfx-rs developers |
| [wgpu-core-deps-apple](https://github.com/gfx-rs/wgpu) | 27.0.0 | MIT OR Apache-2.0 | gfx-rs developers |
| [wgpu-core-deps-windows-linux-android](https://github.com/gfx-rs/wgpu) | 27.0.0 | MIT OR Apache-2.0 | gfx-rs developers |
| [wgpu-hal](https://github.com/gfx-rs/wgpu) | 27.0.4 | MIT OR Apache-2.0 | gfx-rs developers |
| [wgpu-types](https://github.com/gfx-rs/wgpu) | 27.0.1 | MIT OR Apache-2.0 | gfx-rs developers |
| [wide](https://github.com/Lokathor/wide) | 1.8.0 | Zlib OR Apache-2.0 OR MIT | Lokathor |
| [widestring](https://github.com/VoidStarKat/widestring-rs) | 1.2.1 | MIT OR Apache-2.0 |  |
| [winapi-util](https://github.com/BurntSushi/winapi-util) | 0.1.11 | Unlicense OR MIT | Andrew Gallant |
| [window_clipboard](https://github.com/hecrj/window_clipboard) | 0.5.1 | MIT | Héctor Ramón Jiménez |
| [windows](https://github.com/microsoft/windows-rs) | 0.58.0, 0.62.2 | MIT OR Apache-2.0 | Microsoft |
| [windows-collections](https://github.com/microsoft/windows-rs) | 0.3.2 | MIT OR Apache-2.0 |  |
| [windows-core](https://github.com/microsoft/windows-rs) | 0.58.0, 0.62.2 | MIT OR Apache-2.0 | Microsoft |
| [windows-future](https://github.com/microsoft/windows-rs) | 0.3.2 | MIT OR Apache-2.0 |  |
| [windows-implement](https://github.com/microsoft/windows-rs) | 0.58.0, 0.60.2 | MIT OR Apache-2.0 | Microsoft |
| [windows-interface](https://github.com/microsoft/windows-rs) | 0.58.0, 0.59.3 | MIT OR Apache-2.0 | Microsoft |
| [windows-link](https://github.com/microsoft/windows-rs) | 0.2.1 | MIT OR Apache-2.0 |  |
| [windows-numerics](https://github.com/microsoft/windows-rs) | 0.3.1 | MIT OR Apache-2.0 |  |
| [windows-result](https://github.com/microsoft/windows-rs) | 0.2.0, 0.4.1 | MIT OR Apache-2.0 | Microsoft |
| [windows-strings](https://github.com/microsoft/windows-rs) | 0.1.0, 0.5.1 | MIT OR Apache-2.0 | Microsoft |
| [windows-sys](https://github.com/microsoft/windows-rs) | 0.52.0, 0.59.0, 0.61.2 | MIT OR Apache-2.0 | Microsoft |
| [windows-targets](https://github.com/microsoft/windows-rs) | 0.52.6 | MIT OR Apache-2.0 | Microsoft |
| [windows-threading](https://github.com/microsoft/windows-rs) | 0.2.1 | MIT OR Apache-2.0 |  |
| [windows_aarch64_msvc](https://github.com/microsoft/windows-rs) | 0.52.6 | MIT OR Apache-2.0 | Microsoft |
| [windows_x86_64_msvc](https://github.com/microsoft/windows-rs) | 0.52.6 | MIT OR Apache-2.0 | Microsoft |
| [winit](https://github.com/rust-windowing/winit) | 0.30.13 | Apache-2.0 | The winit contributors, Pierre Krieger |
| [winnow](https://github.com/winnow-rs/winnow) | 0.7.15, 1.0.4 | MIT |  |
| [winresource](https://github.com/BenjaminRi/winresource) | 0.1.31 | MIT | Max Resch |
| [x11-dl](https://github.com/AltF02/x11-rs) | 2.21.0 | MIT | daggerbot, Erle Pereira, AltF02 |
| [x11rb](https://github.com/psychon/x11rb) | 0.13.2 | MIT OR Apache-2.0 | Uli Schlachter, Eduardo Sánchez Muñoz, notgull |
| [x11rb-protocol](https://github.com/psychon/x11rb) | 0.13.2 | MIT OR Apache-2.0 | Uli Schlachter, Eduardo Sánchez Muñoz, notgull |
| [xcursor](https://github.com/esposm03/xcursor-rs) | 0.3.11 | MIT | Samuele Esposito |
| [xkbcommon-dl](https://github.com/rust-windowing/xkbcommon-dl) | 0.4.2 | MIT | Francesca Frangipane |
| [xkeysym](https://github.com/notgull/xkeysym) | 0.2.1 | MIT OR Apache-2.0 OR Zlib | John Nunley |
| [xml-rs](https://github.com/kornelski/xml-rs) | 0.8.29 | MIT | Vladimir Matveev |
| [xmlwriter](https://github.com/RazrFalcon/xmlwriter) | 0.1.0 | MIT | Evgeniy Reizner |
| [yaml-rust](https://github.com/chyh1990/yaml-rust) | 0.4.5 | MIT/Apache-2.0 | Yuheng Chen |
| [yazi](https://github.com/dfrg/yazi) | 0.2.1 | Apache-2.0 OR MIT | Chad Brokaw |
| [zbus](https://github.com/z-galaxy/zbus/) | 5.19.0 | MIT | Zeeshan Ali Khan |
| [zbus_macros](https://github.com/z-galaxy/zbus/) | 5.19.0 | MIT | Marc-André Lureau, Zeeshan Ali Khan |
| [zbus_names](https://github.com/z-galaxy/zbus/) | 4.3.4 | MIT | Zeeshan Ali Khan |
| [zcheapstr](https://github.com/z-galaxy/zcheapstr/) | 1.1.0 | MIT | Zeeshan Ali Khan |
| [zeno](https://github.com/dfrg/zeno) | 0.3.3 | Apache-2.0 OR MIT | Chad Brokaw |
| [zerocopy](https://github.com/google/zerocopy) | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT |  |
| [zerocopy-derive](https://github.com/google/zerocopy) | 0.8.59 | BSD-2-Clause OR Apache-2.0 OR MIT |  |
| [zeroize](https://github.com/RustCrypto/utils) | 1.9.2 | Apache-2.0 OR MIT | The RustCrypto Project Developers |
| [zeroize_derive](https://github.com/RustCrypto/utils) | 1.5.0 | Apache-2.0 OR MIT | The RustCrypto Project Developers |
| [zip](https://github.com/zip-rs/zip2) | 9.10.0 | MIT | Mathijs van de Nes, Marli Frost, Ryan Levick, Chris Hennick |
| [zlib-rs](https://github.com/trifectatechfoundation/zlib-rs) | 0.6.8 | Zlib |  |
| [zmij](https://github.com/dtolnay/zmij) | 1.0.23 | MIT | David Tolnay |
| [zune-core](https://github.com/etemesi254/zune-image) | 0.5.0 | MIT OR Apache-2.0 OR Zlib |  |
| [zune-inflate](https://github.com/etemesi254/zune-image/tree/main/zune-inflate) | 0.2.54 | MIT OR Apache-2.0 OR Zlib |  |
| [zune-jpeg](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg) | 0.5.8 | MIT OR Apache-2.0 OR Zlib | caleb |
| [zvariant](https://github.com/z-galaxy/zbus/) | 5.15.0 | MIT | Zeeshan Ali Khan |
| [zvariant_derive](https://github.com/z-galaxy/zbus/) | 5.15.0 | MIT | Zeeshan Ali Khan |
| [zvariant_utils](https://github.com/z-galaxy/zbus/) | 4.2.0 | MIT | Zeeshan Ali Khan, turbocooler |

Their copyright notices and licenses are in the [license texts](THIRD-PARTY-LICENSES.txt), which come with every download.

## Tools

These build, check and package Apochromatic. They are not in the app.

| Project | How it helps | By and license |
|---|---|---|
| [Cargo](https://github.com/rust-lang/cargo), [rustfmt](https://github.com/rust-lang/rustfmt), [Clippy](https://github.com/rust-lang/rust-clippy), [bindgen](https://github.com/rust-lang/rust-bindgen) | Build and check the Rust code | The Rust Project · MIT or Apache-2.0; bindgen: BSD-3-Clause |
| [LLVM](https://llvm.org), [CMake](https://cmake.org), [Ninja](https://ninja-build.org), [NASM](https://www.nasm.us), [vcpkg](https://github.com/microsoft/vcpkg) | Build the C and C++ libraries | LLVM Project · Apache-2.0; Kitware · BSD-3-Clause; the Ninja authors · Apache-2.0; the NASM authors · BSD-2-Clause; Microsoft · MIT |
| [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) | Checks licenses and security notices | Embark Studios · MIT or Apache-2.0 |
| [WiX Toolset](https://wixtoolset.org), [winresource](https://github.com/BenjaminRi/winresource) | The Windows installer, and the icon of the app | FireGiant and the WiX contributors · MS-RL; Max Resch · MIT |
| [nFPM](https://nfpm.goreleaser.com), [appimagetool](https://github.com/AppImage/appimagetool) | The .deb and .rpm packages, and the AppImage | GoReleaser · MIT; AppImage · MIT |
| [Flatpak](https://flatpak.org), [Freedesktop SDK](https://freedesktop-sdk.io), [flatpak-builder-tools](https://github.com/flatpak/flatpak-builder-tools) | The Flatpak package | Flatpak · LGPL-2.1-or-later; Freedesktop SDK · MIT; Flatpak · MIT |
| [GitHub Actions](https://github.com/actions), [rust-toolchain](https://github.com/dtolnay/rust-toolchain), [rust-cache](https://github.com/Swatinem/rust-cache), [flatpak-github-actions](https://github.com/flathub-infra/flatpak-github-actions) | Build and test every change | GitHub · MIT; David Tolnay · MIT; Arpad Borsos · LGPL-3.0; Flathub · MIT |
| [Python](https://www.python.org), [fontTools](https://github.com/fonttools/fonttools), [uv](https://github.com/astral-sh/uv) | Our scripts, and the fonts made smaller for the app | Python Software Foundation · PSF-2.0; the fontTools authors · MIT; Astral · MIT or Apache-2.0 |
| [Pillow](https://python-pillow.github.io), [NumPy](https://numpy.org), [PyMuPDF](https://github.com/pymupdf/PyMuPDF) | Make the sample files in the pictures | Jeffrey A. Clark and contributors · MIT-CMU; the NumPy Developers · BSD-3-Clause; Artifex Software · AGPL-3.0 |
| [python-docx](https://github.com/python-openxml/python-docx), [python-pptx](https://github.com/scanny/python-pptx), [openpyxl](https://openpyxl.readthedocs.io) | Make the sample Office files | Steve Canny · MIT; Steve Canny · MIT; Eric Gazoni, Charlie Clark · MIT |

## Tested against

We compare our pages and values with these projects, or open their public test files. They are not in the app.

| Project | How it helps | By and license |
|---|---|---|
| [LibreOffice](https://www.libreoffice.org) | Its test files, and its pages next to ours | The Document Foundation · MPL-2.0 |
| [Apache POI](https://poi.apache.org), [Apache Tika](https://tika.apache.org) | Test files for Office formats | The Apache Software Foundation · Apache-2.0 |
| [PDF.js](https://mozilla.github.io/pdf.js/), [py-pdf samples](https://github.com/py-pdf/sample-files) | Test files for PDF | Mozilla · Apache-2.0; py-pdf · CC-BY-SA-4.0 |
| [PDFium](https://pdfium.googlesource.com/pdfium/), [pypdfium2](https://github.com/pypdfium2-team/pypdfium2), [Poppler](https://poppler.freedesktop.org), [Ghostscript](https://ghostscript.com) | Their pages next to ours | Google · BSD-3-Clause and Apache-2.0; the pypdfium2 team · Apache-2.0 or BSD-3-Clause; the Poppler developers · GPL; Artifex Software · AGPL-3.0 |
| [pydicom](https://pydicom.github.io) | Test files and values for medical images | Darcy Mason and contributors · MIT |
| [libjxl](https://github.com/libjxl/libjxl), [psd-tools](https://github.com/psd-tools/psd-tools) | Test files and values for JPEG XL, and for Photoshop files | The JPEG XL Project Authors · BSD-3-Clause; Kota Yamaguchi · MIT |
| [Pillow](https://github.com/python-pillow/Pillow), [OpenEXR images](https://github.com/AcademySoftwareFoundation/openexr-images), [libavif](https://github.com/AOMediaCodec/libavif), [rawpy](https://github.com/letmaik/rawpy) | Test files for pictures and photos | Each under the license of its project |
| [Apache Parquet](https://github.com/apache/parquet-testing), [pandas](https://pandas.pydata.org), [haven](https://haven.tidyverse.org), [pyreadstat](https://github.com/Roche/pyreadstat) | Test files for data | Each under the license of its project |
| [numbers-parser](https://github.com/masaccio/numbers-parser), [libetonyek](https://github.com/LibreOffice/libetonyek) | Test files for Pages, Keynote and Numbers | Jon Connell · MIT; The Document Foundation · MPL-2.0 |
| [Project Gutenberg](https://www.gutenberg.org), [sample_reading_media](https://github.com/clach04/sample_reading_media) | Books | Public domain, or as each file says |

## Projects we learned from

While planning Apochromatic we looked at how these projects solve the same problems. None of their code is in the app. None of them has endorsed it.

### Their findings helped

We used facts, measurements, documentation or test results from these, and wrote the code ourselves.

| Project | How it helps | By and license |
|---|---|---|
| [f-office](https://github.com/f-hq/f-office) | How Word lays out a page | Onur Solmaz and contributors · MIT |
| [Oxi](https://github.com/Ryujiyasu/oxi) | How PowerPoint measures lines and colors | Ryuji Yasukochi · MPL-2.0 |
| [iwork-viewer](https://github.com/flyfish-dev/iwork-viewer) | How Pages, Keynote and Numbers store their contents | flyfish-dev · Apache-2.0 |
| [foliate-js](https://github.com/johnfactotum/foliate-js), [libmobi](https://github.com/bfabiszewski/libmobi) | How Kindle books are stored | John Factotum · MIT; Bartek Fabiszewski · LGPL-3.0 |
| [Asciidoctor](https://asciidoctor.org), [asciidoc-parser](https://github.com/asciidoc-rs/asciidoc-parser), [asciidoc-html5](https://github.com/asciidoc-rs/asciidoc-html5) | The rules of AsciiDoc | The Asciidoctor project · MIT; asciidoc-rs · MIT or Apache-2.0 |
| [Docutils](https://docutils.sourceforge.io), [Sphinx](https://www.sphinx-doc.org), [rust-rst](https://github.com/flying-sheep/rust-rst) | The rules of reStructuredText | The Docutils project · public domain; the Sphinx team · BSD-2-Clause; Philipp A. · MIT or Apache-2.0 |
| [PSPP](https://www.gnu.org/software/pspp/) | How SPSS files are stored | The GNU Project · GPL-3.0-or-later |
| [RawTherapee](https://www.rawtherapee.com) | The idea of matching a RAW photo to the camera's own picture | The RawTherapee team · GPL-3.0 |

### We looked at these

They showed what is possible, and which formats people care about.

| Project | How it helps | By and license |
|---|---|---|
| [ibis-office](https://github.com/ibisjp/ibis-office), [leanrows](https://github.com/abooodbah/leanrows), [gridpeek](https://github.com/toshima1051/gridpeek), [sheet-lens](https://github.com/wangjianguo0405/sheet-lens), [parquet-ui](https://github.com/wyatt-herkamp/parquet-ui) | Office files and spreadsheets | ibisjp · AGPL-3.0 with an added condition; Abdulfatah Bahbouh · MIT; toshima1051 · MIT; WangJianGuo · no license given; Wyatt Herkamp · MIT or Apache-2.0 |
| [rtf.js](https://github.com/tbluemel/rtf.js), [file-viewer](https://github.com/flyfish-dev/file-viewer), [dvi2html](https://github.com/kisonecat/dvi2html), [rtex](https://github.com/yingkitw/rtex), [mdr](https://github.com/CleverCloud/mdr) | Other documents | Thomas Bluemel · MIT; flyfish-dev · Apache-2.0; Jim Fowler · MIT; Ying Kit Wong · no license given; Clever Cloud · MIT |
| [pxd-viewers](https://github.com/Absolute-Value/pxd-viewers), [strata](https://github.com/ethanstoner/strata), [CDViewer](https://github.com/pejmanS21/CDViewer) | Pictures and other viewers | Keisuke · CC-BY-ND-4.0; Ethan Stoner · MIT; Pejman Samadi · Apache-2.0 |
| [NiiVue](https://github.com/niivue/niivue), [Cornerstone3D](https://github.com/cornerstonejs/cornerstone3D), [Viv](https://github.com/hms-dbmi/viv), [nifti-rs](https://github.com/Enet4/nifti-rs), [fits-viewer](https://github.com/Sam-de-Ham/fits-viewer) | Scans, microscope pictures and pictures of the sky | NiiVue · BSD-2-Clause; Open Health Imaging Foundation · MIT; the Viv authors · MIT; Eduardo Pinho · MIT or Apache-2.0; Sam-de-Ham · MIT |
| [edf-rs](https://github.com/BitFlaker/edf-rs), [c3dio](https://github.com/biomechanics-foundation/c3dio), [OpenCap Visualizer](https://github.com/Seeeeeyo/opencap-visualizer) | Recorded signals and motion | BitFlaker · Apache-2.0; Biomechanics Foundation · Apache-2.0; Selim Gilon · Apache-2.0 |
| [Mol*](https://molstar.org), [F3D](https://f3d.app), [Rerun](https://rerun.io), [Brush](https://github.com/ArthurBrussee/brush), [CesiumJS](https://github.com/CesiumGS/cesium), [monster-step-viewer](https://github.com/virtualritz/monster-step-viewer) | 3D models, molecules and maps | Mol* contributors · MIT; Kitware and the F3D authors · BSD-3-Clause; Rerun · MIT or Apache-2.0; Arthur Brussee · Apache-2.0; CesiumJS Contributors · Apache-2.0; Moritz Mœller · MIT or Apache-2.0 |

## Standards and documentation

File formats can be read because people wrote down how they work. Our readers follow the published documents of Ecma International, Microsoft, Adobe, the W3C, the Unicode Consortium, NEMA for DICOM, StataCorp, Google for Protocol Buffers, Apple for early Keynote files, and Donald Knuth and the TeX community.

## Thank you

Thank you to everyone above, to the many people who helped these projects without being named, and to everyone who corrects a translation. If a name, a link or a license is wrong or missing, please [send us a correction](https://github.com/ajhcs/Apochromatic/pulls).
