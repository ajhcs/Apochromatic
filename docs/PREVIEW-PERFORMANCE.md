# Lessons from opening and exporting previews

The [first DICOM experiment](FORMAT-RESEARCH.md) reduced median open time for the 1841 × 1955 RG1 X-ray from 44.82 ms to 24.13 ms. Two changes worked together. The decoder mapped stored samples straight into display pixels, and the sidebar stopped scanning the whole image for a tiny thumbnail. The experiment did not isolate the contribution of each change.

## What carries over

* **Start with the first visible content.** Photoshop already has a merged image. Seek past layer data and decode that composite. For comics, index the archive once, open the selected page and prefetch adjacent pages one at a time. Release full images more than one page away. Keep at most eight thumbnails on either side of the selected page (under 15 MiB of RGBA8 thumbnail data in total). This approach is also worth testing for long TIFFs and paginated books.
* **Make the size of a thumbnail determine how much work it costs.** For raster images larger than four times the sidebar target, precompute coordinates per axis and average four samples directly into each output pixel. Only the sidebar uses this approximation. Fine patterns can alias. The viewer, zoom and export use the full frame.
* **Avoid an extra full-sized surface.** A single 3840 × 2160 RGBA8 copy costs 31.6 MiB. Pass a shared byte handle to the export worker, borrow the pixels for encoding and move compressed buffers into metadata handling. The SVG renderer now removes alpha premultiplication in place. Farbfeld converts 16-bit channels in 8 KiB blocks. JPEG XL expands short rows backwards in the output buffer.
* **Move repeated math out of the pixel loop.** DICOM uses a lookup table for windowing. OpenEXR export uses the same idea for the 256 possible sRGB channel values. Verify the transfer function and keep alpha linear.
* **Pay for metadata only when needed.** Existing photo exports can transfer metadata to JPEG, PNG, WebP and TIFF. Display exports from documents, diagrams and the new preview formats skip the original-file read. PNG uses a single channel only after verifying every pixel is opaque gray. Never assume an X-ray export is anonymous. Text burned into pixels survives.
* **Measure first use separately.** Standalone Mermaid diagrams reuse the SVG viewer. Plain ASCII diagrams use bundled fonts and fast layout metrics. Other scripts can trigger system font discovery. The parsed vector tree survives zooming and export. Keep external images disabled for generated diagrams.

## Existing image exports

A local before/after harness used the RG1 display PNG (1841 × 1955) decoded once, with 20 timed iterations after a warm-up. It reproduced the previous frame copy, encoder and metadata transfer, then compared that with the borrowed buffer and owned metadata path. These figures include reading the original for metadata when applicable. They exclude the output write, file picker and UI. Measurements are in milliseconds.

| Target | Previous median / p95 | Updated median / p95 |
|---|---:|---:|
| PNG | 66.53 / 68.40 | 58.04 / 59.36 |
| JPEG quality 92 | 84.83 / 86.54 | 78.67 / 80.35 |
| BMP | 19.66 / 20.43 | 10.61 / 11.63 |

BMP benefits from skipping the source read entirely. Results describe this machine and sample. The harness used the respective builds and dependencies, so the differences reflect the combined changes.

## Preview checks

The Windows development build used optimization level 2 and no debug info. Each file ran in its own test process. Open measures file I/O after type detection, decoding, a sidebar thumbnail and creation of the image handle. For a comic this includes opening the index and decoding page one. For Mermaid it includes layout and a 1× rasterization. Export encodes a PNG and writes it atomically. On the first run the test decodes that PNG and checks its dimensions and every RGBA byte outside the timer. The next 20 iterations give the warm median and nearest-rank p95 in milliseconds. App startup, dialogs, GPU upload and presentation are outside these timings.

| Fixture | Dimensions | First open | Warm open median / p95 | PNG median / p95 | Peak MiB |
|---|---:|---:|---:|---:|---:|
| JPEG XL bicycles | 1024 × 631 | 361.74 | 159.61 / 429.56 | 37.39 / 85.16 | 37.2 |
| JPEG XL alpha_triangles | 1024 × 1024 | 173.28 | 182.04 / 199.86 | 22.14 / 23.47 | — |
| JPEG XL sunset_logo | 924 × 1386 | 352.93 | 372.87 / 441.86 | 24.51 / 25.63 | 120.0 |
| PSD advanced-blending | 1200 × 628 | 10.46 | 11.48 / 13.23 | 6.63 / 8.65 | 19.0 |
| PSD gray1 | 1800 × 1200 | 22.95 | 23.84 / 30.35 | 12.04 / 14.06 | — |
| CBZ preview | 1360 × 796 | 28.31 | 19.59 / 24.37 | 9.53 / 11.39 | 20.8 |
| Mermaid flowchart | 775 × 178 | 57.71 | 56.96 / 61.44 | 5.39 / 6.26 | 18.7 |
| Mermaid sequence | 450 × 285 | 13.92 | 11.69 / 14.44 | 4.92 / 6.22 | — |
| Farbfeld gradient | 512 × 512 | 9.97 | 9.47 / 11.60 | 8.69 / 9.72 | 19.3 |
| DICOM RG1_UNCR | 1841 × 1955 | 29.24 | 31.34 / 37.41 | 27.74 / 30.37 | 50.0 |
| RG1_UNCR display PNG | 1841 × 1955 | 69.95 | 67.27 / 73.66 | 128.95 / 144.60 | 49.6 |

Peak working set came from a separate Windows test process per sample, polling PeakWorkingSet64 every 10 ms during the 21 open and export cycles. This covers the test harness, decoded pixels, thumbnail generation, encoding and round-trip check. The desktop window and GPU are outside the measurement. A dash marks an unmeasured case.

The first run on this build overlapped other Rust builds. JPEG XL bicycles reached 348 ms at p95, alpha_triangles reached 745 ms and sunset_logo reached 1.60 s. The RG1 PNG reached 343 ms at p95 for open and 677 ms for export. The table gives a repeat run. System load can dominate these measurements. The complex JPEG XL cases still warrant profiling before promising instant previews.

An earlier build, before the final thumbnail changes, opened bicycles in a median of 28.18 ms and sunset_logo in 238.52 ms. The four-sample thumbnail optimization applies only above 1920 pixels on the long side, so neither JPEG XL case exercised it. The runs had different background loads and cannot isolate a change in decoder speed.

## Samples and scope

* [JPEG XL conformance fixtures](https://github.com/libjxl/conformance/tree/b1d0f990b03e57bf6d137c365cd5dc8b470b9191/testcases) use the `input.jxl` in each named directory. Six stills including oriented, grayscale and premultiplied-alpha examples were compared with libjxl 0.13.0 after color normalization. The largest difference was under 1.5 levels on a 0–255 scale. Animated JPEG XL is unsupported. The reader caps encoded files at 256 MiB, output at 32 × 1024² pixels and tracked grids at 512 MiB. Grid tracking covers only part of process memory.
* [Photoshop test files](https://github.com/psd-tools/psd-tools/tree/025282451bdc1e8e63df86302bf2c042cbc591e3/tests/psd_files) matched psd-tools 1.28.0 with ICC conversion disabled across 6,225,149 pixels in seven files. Preview reads raw or PackBits 8-bit RGB or grayscale PSD composites. Layer reconstruction, ICC conversion, PSB, ZIP compression and higher bit depths remain out of scope.
* The CBZ contained three project screenshots. All pages matched the individual images. Use stored or deflated ZIP with JPEG, PNG, WebP, GIF or BMP pages. Only still frames are shown. Limits include 4,096 entries, a 4 MiB directory, 32 MiB per expanded entry and 24 × 1024² pixels per page. There is no disk extraction.
* Two local Mermaid examples covered a five-node flowchart and a sequence diagram. These are standalone UTF-8 files with a 64 KiB source limit and graph limits including 256 nodes and 512 edges. Renderer coverage varies by syntax. Embedded initialization settings and external images are disabled.
* The 512 × 512 Farbfeld test uses 16-bit big-endian RGBA samples `[128*x, 128*y, 128*(x XOR y), 65535]`. Preview rounds to 8-bit channels. The DICOM sample comes from [pydicom-data](https://github.com/pydicom/pydicom-data/tree/master/data_store/data). Display PNGs retain the rendered pixels, losing any extra source precision or document structure.

## Repeat the check

From a PowerShell session configured for the normal Windows build, set the path to a local public fixture. The samples and generated binaries stay under the ignored `target` directory.

```powershell
$env:CARGO_PROFILE_DEV_OPT_LEVEL = "2"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:PREVIEW_SAMPLE = (Resolve-Path "target/format-tests/jxl/bicycles.jxl").Path
cargo test --locked -p apochromatic --lib preview_and_export -- --ignored --nocapture
```

For future changes, compare identical files and builds under similar system load. Check both startup to first visible frame and peak memory separately. Keep a difficult sample in the suite so the median of a small example cannot hide expensive cases.

## Stress folder results

`stress_folder` in `crates/apochromatic/src/image/window/stress.rs` takes a folder and runs every file through the code the app opens it with: `load` for images, SVG and Mermaid, the comic reader for CBZ, the MuPDF engine for PDF (open, page sizes and labels, parse and draw page 1 at a scale that fits 1600 × 1000), and, for the results below, the Markdown window's load step for Markdown and text. Text is now measured by `crates/apochromatic/examples/text_bench.rs`, which draws the window too. Each file gets a fresh process, three times. A process reads and decodes once for the first-open figure, repeats that ten times for the warm median, then encodes the display pixels to PNG eleven times with the app's own export function. The parent then reads the child's peak working set. PowerPoint extensions and folders named `Sources` are skipped. Pages or frames counts pages for PDF and CBZ and frames for animations.

```powershell
$env:CARGO_PROFILE_DEV_OPT_LEVEL = "2"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
$env:STRESS_DIR = "C:\path\to\folder"
$env:STRESS_OUT = "C:\path\to\results"   # keeps display PNGs and results.md
$env:STRESS_RUNS = "3"                       # processes per file
$env:STRESS_ONLY = "03 - Photos,04 - Camera" # optional, comma separated path pieces
cargo test --locked -p apochromatic --lib stress_folder -- --ignored --nocapture
```

HEIC and AVIF load `heif.dll` at run time, so put a folder holding it on `PATH` for development builds.

**How far to trust the numbers.** The 66 files in folders 01 to 07 ran on a 32-thread Windows machine while other agents were building (10 to 26 compiler processes). Medians below are from the last of three full sessions. A `*` marks a figure whose three processes disagreed by more than 30 percent of their median, which is most of the slow rows, so read the slow ones as a range. For the slowest files the lowest median seen in any session was: War and Peace 2.8 s, Canon CR2 1.8 s, Mermaid code flow 1.3 s, Unicode database 1.3 s, Nikon NEF 1.5 s, Zoo JPEG 2000 0.65 s, 45 MP JPEG 0.45 s. Open times exclude app start, GPU upload and drawing.

### By first open

| File | Kind | Pixels | Pages or frames | First open | Warm | PNG export | Peak MiB |
|---|---|---|---:|---:|---:|---:|---:|
| War and Peace - Tolstoy.txt | Text | 66041 lines, 566333 words | 1 | 4561.3 | 4691.2* | - | 1104 |
| Canon 5D Mark II.CR2 | Raw | 5616x3744 | 1 | 2772.2* | 4854.4* | 804.6* | 762 |
| Mermaid code flow.mmd | Mermaid | 6893x2712 | 1 | 2222.8* | 4520.4* | 41.1* | 164 |
| Unicode database.txt | Text | 40116 lines, 161479 words | 1 | 1631.4 | 1493.1* | - | 603 |
| Earth from the ISS.NEF | Raw | 4928x3280 | 1 | 1485.8* | 1399.9* | 339.8 | 583 |
| Zoo conformance.jp2 | Jpeg2000 | 3906x2602 | 1 | 651.1 | 664.0 | 176.9* | 146 |
| Fronalpstock - 45 MP.jpg | Jpeg | 10109x4542 | 1 | 557.8* | 592.0* | 2114.3* | 506 |
| Fifty-node benchmark.mmd | Mermaid | 4651x429 | 1 | 514.2* | 630.4* | 7.5 | 32 |
| Rust release notes.md | Markdown | 16585 lines, 75916 words | 1 | 474.0* | 225.4* | - | 67 |
| CommonMark specification.md | Markdown | 9814 lines, 25583 words | 1 | 416.2* | 41.9* | - | 42 |
| Earth at Night - NASA.pdf | Pdf | 910x1000 | 200 | 412.4* | 427.5* | 35.9* | 96 |
| World boundaries - 2212 paths.svg | Svg | 2754x1398 | 1 | 310.1 | 290.5 | 11.7 | 47 |
| Sunset logo - 218 bytes.jxl | JpegXl | 924x1386 | 1 | 242.7 | 241.4 | 13.2 | 119 |
| Google animation - 100 frames.webp | WebP | 300x225 | 100 | 201.3 | 187.8 | 5.2 | 39 |
| HDR bridge panorama.hdr | Hdr | 2048x1024 | 1 | 200.5* | 184.7* | 108.5* | 80 |
| Architectural plans.pdf | Pdf | 708x1000 | 1 | 170.2 | 140.8 | 8.5* | 40 |
| Mixed pages - thumbnail stress.cbz | Comic | 4096x4096 | 21 | 152.4* | 133.2* | 231.2* | 145 |
| Model texture - 4K.png | Png | 4096x4096 | 1 | 146.3* | 138.8* | 426.9 | 145 |
| X-ray RG1.dcm | Dicom | 1841x1955 | 1 | 112.2 | 114.3* | 83.0* | 54 |
| Subsampled components.jp2 | Jpeg2000 | 1280x1024 | 1 | 99.9 | 100.2 | 24.4 | 29 |
| Prisms and lenses.exr | OpenExr | 1200x865 | 1 | 95.2 | 85.4 | 20.6 | 50 |
| Earth bump map 4K.jpg | Jpeg | 4096x2048 | 1 | 85.7 | 81.6* | 400.8 | 100 |
| Radio-Craft - August 1936.cbz | Comic | 1530x2207 | 2 | 74.0* | 56.3* | 19.2* | 41 |
| Premultiplied alpha.jxl | JpegXl | 1024x1024 | 1 | 69.4 | 70.3 | 12.1 | 57 |
| Tiled ocean.exr | OpenExr | 1255x876 | 1 | 67.2 | 64.0 | 23.6 | 49 |
| Rotating Earth.gif | Gif | 400x400 | 44 | 63.2 | 62.9 | 7.3 | 40 |
| Spruit sunrise panorama.jpg | Jpeg | 4096x2048 | 1 | 63.2 | 66.0 | 246.1 | 100 |
| Multi-image container.heic | Heif | 1280x854 | 1 | 62.8 | 58.6 | 20.5 | 26 |
| Unicode 17 - 1243 pages.pdf | Pdf | 667x1000 | 1243 | 61.7 | 57.0 | 4.9 | 44 |
| Model texture - 2K.png | Png | 2048x2048 | 1 | 45.6 | 45.0* | 114.7 | 45 |
| Bicycles.jxl | JpegXl | 1024x631 | 1 | 34.8* | 30.0 | 9.4 | 44 |
| Matching animation - 42 frames.gif | Gif | 245x245 | 42 | 33.9 | 31.6 | 5.4 | 21 |
| Channel order and orientation.jxl | JpegXl | 606x500 | 1 | 23.7* | 23.0 | 5.0 | 25 |
| Matching animation - 42 frames.webp | WebP | 245x245 | 42 | 22.6 | 22.2 | 5.0 | 21 |
| Chicago satellite.tif | Tiff | 699x929 | 1 | 19.1 | 18.2 | 30.9 | 21 |
| Wikipedia snapshot.png | Png | 1152x858 | 1 | 18.8 | 19.5* | 39.3* | 22 |
| Wikipedia snapshot.qoi | Qoi | 1152x858 | 1 | 18.4 | 19.9 | 38.2* | 23 |
| Progressive scan.jpg | Jpeg | 650x470 | 1 | 14.3* | 11.8 | 13.0 | 14 |
| HDR Seine.avif | Avif | 400x300 | 1 | 12.7* | 8.8 | 3.4 | 18 |
| Alpha plane.heic | Heif | 512x512 | 1 | 11.5* | 7.4 | 4.1 | 15 |
| JPEG lossless.dcm | Dicom | 256x1024 | 1 | 11.0* | 9.4 | 4.2* | 15 |
| Seine with gain map.avif | Avif | 400x300 | 1 | 10.0 | 5.8 | 3.2 | 17 |
| Grayscale composite.psd | Psd | 1800x1200 | 1 | 9.2 | 9.1 | 4.1 | 27 |
| Bobby Make Believe - nested pages.cbz | Comic | 975x1349 | 4 | 7.7* | 7.2 | 6.9 | 25 |
| Mandrill.tiff | Tiff | 512x512 | 1 | 7.1* | 6.1 | 13.4 | 15 |
| Advanced blending.psd | Psd | 1200x628 | 1 | 7.0 | 7.0 | 4.0 | 16 |
| Large ICC profile.jpg | Jpeg | 425x250 | 1 | 6.9* | 6.7 | 58.3 | 13 |
| Lossless multicolor.webp | WebP | 300x300 | 1 | 5.6 | 4.7 | 6.7 | 12 |
| RGB blend modes.psd | Psd | 530x512 | 1 | 3.4 | 3.5 | 3.7 | 13 |
| MR RLE.dcm | Dicom | 64x64 | 1 | 2.2* | 0.9* | 3.1* | 12 |
| CT grayscale.dcm | Dicom | 128x128 | 1 | 1.9* | 0.9* | 2.9 | 12 |
| Plain RGB.ppm | Pnm | 128x128 | 1 | 1.8 | 1.7 | 3.1 | 11 |
| Multiple icon sizes.ico | Ico | 256x256 | 1 | 1.7* | 1.4* | 4.7 | 11 |
| Strip layout and overviews.tif | Tiff | 278x374 | 1 | 1.4* | 1.1 | 4.8* | 12 |
| Version 5 bitmap.bmp | Bmp | 435x353 | 1 | 1.4* | 1.2 | 7.3 | 12 |
| Plain 16-bit grayscale.pgm | Pnm | 128x128 | 1 | 1.3* | 1.2 | 3.6 | 11 |
| Paletted BMP.bmp | Bmp | 435x353 | 1 | 1.1 | 0.8* | 6.8* | 12 |
| CMYK sample.jpg | Jpeg | 100x100 | 1 | 0.9* | 0.5 | 3.6 | 11 |
| 16-bit TIFF.tiff | Tiff | 157x151 | 1 | 0.7* | 0.4 | 3.4 | 11 |
| Bottom-right origin RLE.tga | Tga | 199x199 | 1 | 0.6* | 0.5 | 3.9 | 11 |
| RGBA 16-bit.png | Png | 32x32 | 1 | 0.4* | 0.2 | 2.1 | 11 |
| QOI with alpha.qoi | Qoi | 162x150 | 1 | 0.4 | 0.3 | 3.0 | 10 |
| ICC profile and V5 header.ico | Ico | 127x64 | 1 | 0.3* | 0.2 | 3.0 | 10 |
| PNG interlaced.png | Png | 32x32 | 1 | 0.3* | 0.1* | 2.5 | 10 |
| Reference edge cases.qoi | Qoi | 256x64 | 1 | 0.2 | 0.2 | 2.4 | 10 |
| Farbfeld alpha.ff | Farbfeld | 32x32 | 1 | 0.1 | 0.1 | 2.7 | 10 |

### By PNG export

| File | Pixels | PNG export | First open |
|---|---|---:|---:|
| Fronalpstock - 45 MP.jpg | 10109x4542 | 2114.3* | 557.8* |
| Canon 5D Mark II.CR2 | 5616x3744 | 804.6* | 2772.2* |
| Model texture - 4K.png | 4096x4096 | 426.9 | 146.3* |
| Earth bump map 4K.jpg | 4096x2048 | 400.8 | 85.7 |
| Earth from the ISS.NEF | 4928x3280 | 339.8 | 1485.8* |
| Spruit sunrise panorama.jpg | 4096x2048 | 246.1 | 63.2 |
| Mixed pages - thumbnail stress.cbz | 4096x4096 | 231.2* | 152.4* |
| Zoo conformance.jp2 | 3906x2602 | 176.9* | 651.1 |
| Model texture - 2K.png | 2048x2048 | 114.7 | 45.6 |
| HDR bridge panorama.hdr | 2048x1024 | 108.5* | 200.5* |
| X-ray RG1.dcm | 1841x1955 | 83.0* | 112.2 |
| Large ICC profile.jpg | 425x250 | 58.3 | 6.9* |
| Mermaid code flow.mmd | 6893x2712 | 41.1* | 2222.8* |
| Wikipedia snapshot.png | 1152x858 | 39.3* | 18.8 |
| Wikipedia snapshot.qoi | 1152x858 | 38.2* | 18.4 |
| Earth at Night - NASA.pdf | 910x1000 | 35.9* | 412.4* |
| Chicago satellite.tif | 699x929 | 30.9 | 19.1 |
| Subsampled components.jp2 | 1280x1024 | 24.4 | 99.9 |
| Tiled ocean.exr | 1255x876 | 23.6 | 67.2 |
| Prisms and lenses.exr | 1200x865 | 20.6 | 95.2 |
| Multi-image container.heic | 1280x854 | 20.5 | 62.8 |
| Radio-Craft - August 1936.cbz | 1530x2207 | 19.2* | 74.0* |
| Mandrill.tiff | 512x512 | 13.4 | 7.1* |
| Sunset logo - 218 bytes.jxl | 924x1386 | 13.2 | 242.7 |
| Progressive scan.jpg | 650x470 | 13.0 | 14.3* |
| Premultiplied alpha.jxl | 1024x1024 | 12.1 | 69.4 |
| World boundaries - 2212 paths.svg | 2754x1398 | 11.7 | 310.1 |
| Bicycles.jxl | 1024x631 | 9.4 | 34.8* |
| Architectural plans.pdf | 708x1000 | 8.5* | 170.2 |
| Fifty-node benchmark.mmd | 4651x429 | 7.5 | 514.2* |
| Rotating Earth.gif | 400x400 | 7.3 | 63.2 |
| Version 5 bitmap.bmp | 435x353 | 7.3 | 1.4* |
| Bobby Make Believe - nested pages.cbz | 975x1349 | 6.9 | 7.7* |
| Paletted BMP.bmp | 435x353 | 6.8* | 1.1 |
| Lossless multicolor.webp | 300x300 | 6.7 | 5.6 |
| Matching animation - 42 frames.gif | 245x245 | 5.4 | 33.9 |
| Google animation - 100 frames.webp | 300x225 | 5.2 | 201.3 |
| Channel order and orientation.jxl | 606x500 | 5.0 | 23.7* |
| Matching animation - 42 frames.webp | 245x245 | 5.0 | 22.6 |
| Unicode 17 - 1243 pages.pdf | 667x1000 | 4.9 | 61.7 |
| Strip layout and overviews.tif | 278x374 | 4.8* | 1.4* |
| Multiple icon sizes.ico | 256x256 | 4.7 | 1.7* |
| JPEG lossless.dcm | 256x1024 | 4.2* | 11.0* |
| Alpha plane.heic | 512x512 | 4.1 | 11.5* |
| Grayscale composite.psd | 1800x1200 | 4.1 | 9.2 |
| Advanced blending.psd | 1200x628 | 4.0 | 7.0 |
| Bottom-right origin RLE.tga | 199x199 | 3.9 | 0.6* |
| RGB blend modes.psd | 530x512 | 3.7 | 3.4 |
| Plain 16-bit grayscale.pgm | 128x128 | 3.6 | 1.3* |
| CMYK sample.jpg | 100x100 | 3.6 | 0.9* |
| HDR Seine.avif | 400x300 | 3.4 | 12.7* |
| 16-bit TIFF.tiff | 157x151 | 3.4 | 0.7* |
| Seine with gain map.avif | 400x300 | 3.2 | 10.0 |
| MR RLE.dcm | 64x64 | 3.1* | 2.2* |
| Plain RGB.ppm | 128x128 | 3.1 | 1.8 |
| QOI with alpha.qoi | 162x150 | 3.0 | 0.4 |
| ICC profile and V5 header.ico | 127x64 | 3.0 | 0.3* |
| CT grayscale.dcm | 128x128 | 2.9 | 1.9* |
| Farbfeld alpha.ff | 32x32 | 2.7 | 0.1 |
| PNG interlaced.png | 32x32 | 2.5 | 0.3* |
| Reference edge cases.qoi | 256x64 | 2.4 | 0.2 |
| RGBA 16-bit.png | 32x32 | 2.1 | 0.4* |

### Correctness

Each display PNG was compared with a second decoder (Pillow 11.3, ffmpeg, pdftoppm) and looked at next to it.

* Pixel-identical or within five levels on 8-bit samples (the largest, on two JPEGs, is a decoder rounding difference): the first page of all three CBZ files (and the page order, with page 10 after page 9 and page 82 before 106), JPEG, PNG, QOI, TGA, BMP, PNM, WebP and GIF frames, 16-bit TIFF, 16-bit PNG, the 16-bit PGM, PSD composites (against ffmpeg), JPEG 2000 (against OpenJPEG through Pillow), JPEG XL (against libjxl), the AVIF gain-map file and HDR AVIF (against Pillow), and HEIC. Animation frame counts are 44, 42, 42 and 100 as listed.
* Checked by hand: the multi-icon ICO opens its 256 pixel image. The ICC and V5 ICO matches a hand parse of its pixels and AND mask exactly (Pillow disagrees). The CT slice equals a min-max stretch of its stored samples (correlation 1.000), and the MONOCHROME1 X-ray is inverted as it should be. The oriented JPEG XL and the bottom-right-origin TGA come out upright. The HEIC with an alpha plane keeps its transparency (ffmpeg ignores it).
* OpenEXR and Radiance HDR are tone mapped to sRGB and clip above 1.0. ffmpeg writes the linear values unencoded, so those two look much darker there and the pictures cannot be compared pixel by pixel. Both look right.
* No second decoder was available for camera RAW, SVG, Mermaid, the compressed DICOM files or Farbfeld. They look plausible.

Real faults:

1. **Large text files exhaust memory and time.** Opening a text file creates the editor content in one step that costs about 340 bytes of memory and 1.4 microseconds per byte of file: War and Peace (3.3 MB, 66,041 lines) took 2.8 to 4.6 s and peaked at 1.1 GiB, and a 9.6 MB copy took 14.4 s and 3.3 GiB. The editor accepts files up to 32 MiB, which extrapolates to about 11 GiB and close to a minute. Reading and counting are a small part (15 to 20 ms for War and Peace).
2. **Embedded ICC profiles were ignored** for JPEG, PNG, TIFF and HEIC (since fixed, see "Large photos in two stages"). The large-profile JPEG shows its stored values, and applying its profile would move the pixels by 9 levels on average and 21 at most. Only JPEG XL is color managed.
3. **Gain maps are not applied.** The AVIF with a gain map shows its SDR base, which matches the catalog's note that this depends on the codec.
4. Not a fault of the app but a trap for tests: without `heif.dll` the four HEIC and AVIF files fail with a missing-library message. A packaged build carries the library.

### Where the time goes

Stage times came from small throwaway timers around the decoder stages. They shared the machine with builds, so treat them as plus or minus 30 percent.

* **Text (War and Peace, 2.8 to 4.6 s).** Nearly all of it is the editor's content constructor, 3.1 to 5.3 s inside the call; Markdown parsing and counting add 15 to 20 ms. I did not profile inside the iced text editor. The best fix is to show the first screen from a line index (a pass over 3 MB takes a few milliseconds) and build the editable content later or in pieces: roughly 4 s to under 50 ms, and memory from 1.1 GiB to tens of MiB, at the cost of editing waiting for the content.
* **Camera RAW (CR2 2.8 s, NEF 1.5 s).** The final loop that turns 21 million developed pixels into bytes takes about 2.0 s of the CR2's 2.8 s, because it does three `powf` calls and a curve lookup per pixel on one thread. The sensor decode is 0.27 s, development 0.41 s and curve matching 0.37 s. A lookup table for the combined sRGB and curve step, with rows split over threads, should cut that loop to 0.1 s or less and the file to about 1.1 s, about 2.5 times faster. Showing the camera's embedded preview or a half-size development first would reach the first picture in about 0.3 s.
* **Mermaid (code flow 1.3 to 2.2 s, fifty nodes 0.45 to 0.8 s).** Layout in mermaid-rs-renderer is 95 to 98 percent of the time. Parsing and writing the SVG each take about 1 ms, and drawing at 1x takes 30 to 100 ms. Lowering its ordering passes to one and turning off its layout objective saved at most 40 to 45 percent, so tuning will not give interactive speed. The practical fixes are a placeholder or progress while it lays out and a profile of the layout upstream. I would not promise better than 2 times.
* **JPEG 2000 (Zoo, 0.65 to 1.3 s).** About 0.75 to 0.9 s is the single call to MuPDF's image decoder (OpenJPEG on one thread). Decoding one resolution level down for the first picture does about a quarter of the work, so fit-to-window could appear in about 0.2 s with the full image following in the background. I have not checked that MuPDF's wrapper exposes the reduction, so this may need a direct OpenJPEG call.
* **45 MP JPEG (0.45 to 0.56 s open, 1.5 to 2.1 s export, 506 MiB).** Decoding takes 265 to 410 ms and widening RGB to RGBA another 80 ms. Decoding at a fraction of the size with a scaling decoder would reach the first picture in about 100 ms. Export is the PNG encoder at its fastest setting on 184 MB: encoding horizontal bands on separate threads and joining the streams should make it about 3 times faster.
* **JPEG XL logo (240 to 390 ms).** `render_frame` takes 250 to 500 ms and the conversion to bytes another 100 to 140 ms. With one thread it took 260 ms and with 16 threads 170 to 340 ms, so most of the work is serial and a 218 byte file does a lot of synthesis. Converting from floats ourselves might save 70 ms. Anything more means profiling the decoder, which I could not do without a sampling profiler. Expect at most a 25 percent gain from our side.

### Observations that are not faults

Markdown pays a one-time cost the first time a file with fenced code opens: a three line example with one fence went from 47 ms to 0.4 ms on the second open, and the CommonMark specification from 416 ms to 42 ms. The cause is probably lazy initialization of syntax highlighting, which I did not confirm.

## Large photos in two stages

The stress folder led to these changes. Old and new optimized builds of the decoder ran alternately on the same 32-thread machine while other work was going on. Times are the best of the runs in milliseconds, file reading included. GPU upload and drawing are not included. Peak memory is the working set of a process that decodes the file once. These figures come from a small harness in release mode, so compare them with each other and not with the stress tables above.

| File | First picture, before | First picture, now | All pixels, before | All pixels, now | Peak MiB before | Peak MiB, first picture | Peak MiB, all pixels |
|---|---:|---:|---:|---:|---:|---:|---:|
| Canon CR2, 21 MP | 2710 | 31 | 2710 | 603 | 675 | 78 | 322 |
| Nikon NEF, 16 MP | 2030 | 33 | 2030 | 476 | 514 | 60 | 260 |
| JPEG, 45 MP | 449 | 41 | 449 | 364 | 326 | 55 | 194 |
| JPEG XL logo, 218 bytes | 241 | 173 | 241 | 173 | 107 | 107 | 107 |
| JPEG XL, 1 MP with alpha | 78 | 53 | 78 | 53 | not measured | not measured | not measured |

Opening a RAW file in the release app and leaving it alone for 6 to 8 seconds, middle of four runs. "Before" developed every RAW file after opening it.

| File | CPU seconds, before | CPU seconds, now | Peak working set MiB, before | Peak MiB, now |
|---|---:|---:|---:|---:|
| Canon CR2 (three runs before) | 7.0 | 1.7 | 533 | 332 |
| Nikon NEF | 6.7 | 1.6 | 475 | 303 |

After that both versions rest at about 0 CPU.

| PNG export | Before, ms | Now, ms | Before, MB | Now, MB |
|---|---:|---:|---:|---:|
| 45 MP photo | 509 | 75 | 69.5 | 59.6 |
| 4K texture | 110 | 17 | 9.20 | 9.20 |

* **First picture.** `preview::first` reads a JPEG of 6 MP or more at 1/2, 1/4 or 1/8 of its size. A baseline file keeps only the low frequencies of each block and unpacks its codes on all threads: every thread starts at a guessed bit, falls into step after a few blocks, and goes on until it meets the next thread's work. Progressive and CMYK files are read whole. A RAW file shows the JPEG the camera stored, trimmed and turned like the developed picture, unless its shape differs by more than 1.5 percent.
* **All pixels.** `window/stages.rs` swaps them in only once they are on the GPU. A JPEG reads them when the zoom, an edit, an export, a print or markup needs them, so a photo that is only looked at never holds its full RGBA copy. A RAW file is not developed just to be looked at, see below. Placement goes by the full size from the start. At actual size a reduced JPEG lies at most a few pixels off until it sharpens, because its last column stands for less than a whole block. If the full pixels cannot be read, the first picture stays and a notice says why. An edit, export or print asked for before the pixels are there is carried out on its own picture, even if another one is on screen by then.
* **RAW files show the camera's picture.** The JPEG stored in the file is the picture for as long as it has the pixels the view needs. When it does not, the largest stored JPEG is read. The RAW data is developed only if that is too small as well, or for an edit, an export, a print or markup. A JPEG up to 1.5 percent smaller than the developed picture counts as full size. Once developed, a picture keeps showing the development until the window lets go of it, two files further on. The inspector says which of the two is on screen.
* **RAW development** runs in bands of 64 rows with 8 rows of margin and looks the sRGB and curve step up in a table. Against the old output, 0.61 percent of the CR2's bytes and 0.34 percent of the NEF's differ, all by one level. The camera's JPEG and the development agree within one level in mean brightness and do not shift against each other. Single colors differ a little more, because the camera renders some hues differently: on the CR2, bright blues turn visibly toward cyan in the development.
* **PNG export** compresses bands of about 1 MiB on all threads and joins them into one zlib stream. Pillow reads the same pixels back.
* **Color profiles** of JPEG, PNG, WebP, TIFF, HEIC and comic pages are applied when the file is read. An sRGB profile is recognized and leaves the pixels alone. Against Little CMS, the large table profile differs by 0.3 levels on average (7 at most) and a CMYK JPEG by 0.5 (4 at most). A CMYK file without a profile looks as before. A saved copy leaves the old profile behind when its pixels were converted, and its EXIF names sRGB.
* **JPEG 2000** is unchanged. MuPDF's image call has no way to ask for a lower resolution. The OpenJPEG inside it has one, so it would take an unsafe call to that library or a patch to the MuPDF wrapper. The pure Rust decoder hayro-jpeg2000 took 690 ms for the half size picture under load, no better than MuPDF's whole decode.
* **Mermaid** layout already ran off the window's thread, and the window shows its waiting state meanwhile. Moving on to another file no longer waits for a slow diagram to finish.

Every other image in folders 03 to 07 decodes to the same bytes as before. The exception is the photo with the large ICC profile, which changes as intended.

## Launch to first picture

Measured on Windows 11 with an i9-14900HX, an NVIDIA RTX 4070 Laptop GPU and Intel graphics, with other builds running. Times are milliseconds since the process was asked for, best / median. Release builds with link-time optimization off, from before the spreadsheet and dataset formats were merged. The files were in the system's cache.

| Step, start window, 4 alternating runs | Before | After |
|---|---:|---:|
| Window made | 72 / 84 | 73 / 76 |
| Graphics instance made (all drivers) | 337 / 357 | on another thread |
| Adapter found | 592 / 596 | on another thread |
| Device, surface and pipelines made | 856 / 864 | on another thread |
| Fonts listed | 891 / 902 | 81 / 84, on another thread |
| **First picture** | **1009 / 1026** | **214 / 243** |
| CPU time until then | 859 / 914 | 344 / 406 |

| First picture of a file | Before | After |
|---|---:|---:|
| 45 MP JPEG (separate sessions, 3 and 4 runs) | 822 / 979 | 237 / 269 |
| Architectural plans, PDF (2 alternating runs, busy computer) | 1598 / 2016 | 702 / 755 |

Loading the graphics driver took about 700 ms, one step after the other, before anything was drawn. On Windows the first frames are now drawn on the CPU, and each window moves to the GPU once that holds its pictures. The CPU renderer had to become faster for it: the first frame of the start window took it about 140 ms and now takes about 60. In the PDF above the page itself takes most of the time.

| Memory after 2 s, start window | Before | After |
|---|---:|---:|
| Own (unique) MB | 148 | 116 |
| Working set MB | 217 | 183 |
| Private MB | 358 | 341 |
| Threads | 71 | 38 |

What is left is the driver. In separate processes on the same computer:

| | Own MB | Own + shared MB |
|---|---:|---:|
| A Vulkan device, no window, nothing drawn | 64 | 117 |
| An iced window with the word "hi", on the GPU | 124 | 203 |
| The same on the CPU | 15 | 32 |
| Apochromatic's start window, on the GPU | 121 | 187 |
| Apochromatic's start window, on the CPU | 34 | 57 |

So a working set under 100 MB is out of reach while a device of this driver is open. The start window is therefore now drawn on the CPU for good, and the graphics device is made only for a document and let go with the last one. That brought the start window to a working set of 33 MB, 18 MB private and 15 threads.

A launch used to wait without limit for an answer from the running app. A killed app keeps its pipe until the driver lets go, for seconds, and never answers, so the next launch showed no window. It now waits one second. In six launches right after a kill the window came after 0.2 to 1.7 s.

### Until the page is sharp

A small PDF took about 6 ms to open and 10 ms to draw, and still took half a second or more to appear. The time went on the window's own thread, in drawing the first frames on the CPU:

* **A page's shadow was worked out for every pixel of the page**, about 80 ms for each full frame. It is now worked out only around the page.
* **Tiles were blended by a general routine**, 3 ms each and again for every damaged area. Opaque ones are now copied a row at a time.
* **Tiles were made twice**, as the window's scale arrived after the first. Tiles now wait until the scale and size are known.
* **The graphics driver's loading held the window up** in some launches. It now starts 150 ms later.
* **A long table of contents was laid out before the page.** It is now read after the page shows.

Milliseconds until every visible page is sharp, or until the first picture for the photo and the workbook. Median (range) of alternating runs of two release builds, link-time optimization off, on the computer above with nothing else building. "Before" already has the CPU start window.

| File | App started with it, before | After | From the start window, before | After |
|---|---:|---:|---:|---:|
| Small PDF | 746 (475–831) | **163 (97–166)** | 548 (461–574) | **107 (88–149)** |
| PDF with 1,243 pages | 1049 (488–1591) | **102 (96–108)** | 507 (448–1039) | **68 (64–74)** |
| Architectural plan, PDF | 1653 (574–1768) | **337 (270–350)** | – | – |
| PDF with many pictures, 41 MB | 757 (502–1023) | **251 (241–258)** | – | – |
| Word document | 848 (616–1362) | **204 (192–213)** | 344 (333–350) | **65 (64–70)** |
| PowerPoint deck | 578 (545–784) | **220 (212–251)** | 474 (294–608) | **155 (93–190)** |
| EPUB book | 382 (368–446) | **184 (175–208)** | – | – |
| Photo | 232 (218–302) | **122 (117–126)** | 175 (168–181) | **67 (63–81)** |
| Excel workbook | 164 (159–187) | **178 (167–184)** | 109 (62–120) | **73 (42–83)** |

Starting with the app's cache folder deleted, 8 runs: small PDF 476 to 102, Word 671 to 189, deck 574 to 205, workbook 163 to 172. The computer switches between a faster and a slower state, which moves whole rows by up to 60 ms; compare within a row.

The workbook is the one file that did not get faster when the app starts with it. Its cells are now drawn in the fonts the file names, which have to be loaded first.

Memory with a document open did not change: a working set of 202 to 269 MB, of which the device above is most.

Scrolling and zooming the 1,243-page PDF, 4 alternating runs: the median frame takes 6.0 to 6.2 ms in both, and 95 in 100 take less than 7.3 to 11.8 ms after and 7.0 to 10.1 ms before. The slowest single frame of a run was 35 to 59 ms after and 18 to 64 ms before.

### Without the graphics card until it is needed

Loading the driver is most of what a small document costs, and most documents are opened, looked at and closed. So a window now stays on the CPU until painting it there proves slow; `vendor/PATCHES.md` has the rule. These numbers are of a first version, which took the card at the first motion. In the joined code, opened hidden on 2026-12-26, a Markdown file (8 MB), a workbook, a PDF and a JPEG that were only looked at still loaded no driver. Two release builds in the shipped profile, hidden, private working set 10 s after opening, median of 2 runs:

| File | Before | After | Memory of the card, before | After |
|---|---:|---:|---:|---:|
| Markdown | 101 MB, 1.46 s of CPU | **8 MB, 0.24 s** | 141 MB | 0 |
| Excel workbook | 90 MB, 1.16 s | **6 MB, 0.33 s** | 141 MB | 0 |
| PowerPoint deck | 103 MB, 1.37 s | **37 MB, 0.51 s** | 149 MB | 0 |
| PDF with 1,243 pages | 137 MB, 1.22 s | **61 MB, 0.31 s** | 149 MB | 0 |
| 45 MP JPEG | 98 MB, 1.27 s | **36 MB, 0.51 s** | 165 MB | 0 |

When a window does take the card, the driver is there after 0.9 to 1 s, and the window then moves over in one step of 94 to 130 ms, about 35 of them for the surface and most of the rest for the first frame. The very first run of a new build took 1.8 s, and 0.7 s for the step. Until then the CPU draws: 14 to 24 ms a frame for scrolling, 50 to 67 ms for zooming a PDF. After the step a window draws and takes as much as before.

The low-power graphics chip was tried as well (`WGPU_POWER_PREF=low`). It takes no memory of its own, but 50 MB more of the app's, and twice as long for a frame.

### Pages that were read

The viewer kept the preview and the parsed page of every page it had shown, so the worker's limit of 48 parsed pages freed nothing. It now keeps those near the view, and drops tiles out of view after five seconds of rest. The 1,243-page PDF, 14 s after so many presses of Page Down:

| Presses | Before | After |
|---:|---:|---:|
| 20 | 281 MB | **78 MB** |
| 300 | 416 MB | **105 to 114 MB** |
| 600 | 543 MB | **141 MB** |

These are of the first version too, in which single presses did not load the driver, about 90 MB of each "before". They do load it now. In the joined code, 600 presses 100 ms apart end at **221 MB** where the build before it takes 553 (one hidden run each, 2026-12-26). What still grows is the text of the pages, about 0.1 MB each. It stays for now. Marking a selection now waits for the text it needs, so it could go too.

Not measured: a first launch after a restart, and the shipped profile. The runs keep their windows hidden: set `APOCHROMATIC_HIDDEN` to an empty folder, and `APOCHROMATIC_STARTUP` to the time in microseconds, to see the steps of a launch. `apo-bench launch` in `tools/bench` measures launches turn by turn, on a desktop that is not shown.

### Memory while idle

What Task Manager shows for an app is its private working set, the memory in use that no other process shares. The figures above are mostly the whole working set, which counts shared parts of Windows too. In these terms, on Windows, hidden, with a window of 1792 by 1036 pixels:

| Start window | Private working set, MB |
|---|---:|
| Before | 14.1 |
| No second copy of the window's picture | 5.0 |
| Installed fonts listed when text needs one, our index of them not kept | 3.4 |

* **Windows keeps the picture of a window itself.** The app had another, 4 bytes for each pixel, and a mask of 1 byte for each. A frame is now drawn into memory that is freed right after, and only where it changed. Windows says when it lost a part. A small change takes 0.24 ms instead of 0.90; a whole frame takes 3.4 instead of 1.0.
* **The index of installed fonts was the largest part of the heap**, 1 MB in 13,000 blocks. The list of the text library, which we suspected, is 0.25 MB.

After a document closed, 12 s later, with the start window open:

| Closed | Before | After |
|---|---:|---:|
| PDF | 41.5 | 8.3 |
| Word document | 39.2 | 10.7 |
| 45 MP photo | 51.3 | 11.5 |

One process opened these in turn, a single run, and "before" had others in between.

* **NVIDIA's Vulkan driver never leaves a process.** In a program that only makes a device and drops everything again, 13 to 32 MB stay. Its Direct3D 12 driver does leave, so Direct3D is now tried first. It frees its memory 6 to 8 s after the last document; a reading before that is far too high. Sometimes it takes longer: 3 of 31 readings after 12 s were some 20 MB higher, and none of 16 after 30 s.
* **Direct3D scrolls as fast and zooms slower.** In a PDF of 1,243 pages, three runs each, a scrolled frame took 6 ms with both, as fast as the screen goes. A zoomed one took 9.4 to 11.2 ms with Direct3D and 5.8 to 8.3 with Vulkan.
* **Threads and fonts shared between documents** are let go 2 s after the last one closes.
* **What is left lies scattered over the heap**, and no process can clean that up from within. So an app that has only its icon in the tray left, 10 s after a document closed, starts a fresh process and ends. That one takes 2.5 MB. `crates/apochromatic/src/successor.rs` tells how no file gets lost on the way.

`apo-bench launch` and `apo-bench steps` in `tools/bench` measure all this without showing a window; the last line of `steps` is the fresh process in the tray. Not measured: AMD and Intel graphics, and the shipped profile.

## Scrolling without a graphics card

A scrolled frame used to be painted anew, all of it. Now the pixels of the last frame move and only what came into view is painted, and painting itself takes about a third of the time. `vendor/PATCHES.md` lists how, under iced_tiny_skia.

Frames per second while a document scrolls on the CPU, before (`a017e1d`) and after. Medians of 5 alternating runs of two release builds with nothing else building, on Windows with 32 threads and a display of 165 Hz. "Four small cores" keeps the app to four efficiency cores.

| Window | File | Four small cores | All cores |
|---|---|---|---|
| 3840 × 2160 | Sheet full of text | 26 → 132 | 41 → 173 |
| | Sheet with few cells filled | 31 → 156 | 47 → 170 |
| | PDF of 40 pages | 18 → 44 | 19 → 80 |
| 1855 × 1330 | Sheet full of text | 71 → 173 | 103 → 165 |
| | Sheet with few cells filled | 90 → 173 | 133 → 165 |
| | PDF of 40 pages | 27 → 178 | 46 → 183 |

About 165 is as fast as this display goes. The processor time for each frame fell by 67 to 92 %, and peak memory by 5 to 13 %. The display had 2560 × 1600 pixels, so part of the larger window lay outside of it. In all three files the scrolled window was the same to the last bit as one painted anew.

To move by whole pixels, the rows and columns of a sheet are now whole pixels high and wide: at a scale of 175 % a row takes 46 pixels instead of 45.5.

A PDF in a large window on four small cores stays under 60, as its pages are rendered at the same time. Not measured: Linux and macOS.

What each frame took in the same runs, before → after, medians:

| Window and cores | File | Frame, ms | 95 in 100 under, ms | Processor time, ms | Peak memory, MB |
|---|---|---|---|---|---|
| 3840 × 2160, four small | Sheet full of text | 38.9 → 7.6 | 46.1 → 9.6 | 36.1 → 7.1 | 78 → 70 |
| | Sheet with few cells filled | 32.6 → 6.4 | 35.2 → 8.3 | 31.0 → 6.0 | 77 → 69 |
| | PDF of 40 pages | 56.8 → 23.0 | 157.9 → 31.6 | 75.6 → 24.6 | 269 → 243 |
| 3840 × 2160, all | Sheet full of text | 24.4 → 5.8 | 26.7 → 7.2 | 23.5 → 4.6 | 79 → 70 |
| | Sheet with few cells filled | 21.3 → 5.9 | 25.3 → 7.1 | 20.9 → 4.0 | 77 → 69 |
| | PDF of 40 pages | 52.4 → 12.6 | 99.2 → 18.1 | 79.8 → 14.3 | 259 → 247 |
| 1855 × 1330, four small | Sheet full of text | 14.1 → 5.8 | 16.0 → 7.2 | 13.5 → 3.1 | 50 → 43 |
| | Sheet with few cells filled | 11.1 → 5.8 | 13.1 → 7.7 | 10.7 → 3.5 | 49 → 45 |
| | PDF of 40 pages | 37.7 → 5.6 | 57.6 → 11.4 | 49.9 → 4.1 | 194 → 182 |

The steps on the way, and what was tried and dropped, are in the [experiment ledger](../experiments/README.md) under `cpu-scroll`, `cpu-paint`, `paint-*` and `frame-buffer`. Opening was not measured again for this change. Flicker was not checked by eye.
