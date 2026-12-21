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
