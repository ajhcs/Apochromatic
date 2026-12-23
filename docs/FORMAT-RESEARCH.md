# Expanding Apochromatic's file previews

GitHub research for Apochromatic 2.5.1 at `25ea49b`. The rankings estimate integration effort from source, dependency manifests and upstream documentation. The original DICOM measurements are below. See [Preview performance](PREVIEW-PERFORMANCE.md) for the subsequent JPEG XL, Photoshop, Farbfeld, CBZ and Mermaid implementations, measurements and design decisions. The candidate tables record the initial proposals.

## DICOM implementation and Windows measurements

The first implementation covers single-frame Part 10 images. The [decoder](../crates/apochromatic-image/src/dicom.rs) uses DICOM-rs 0.10.1. For windowed 16-bit grayscale scans it builds a lookup table and writes RGBA directly from the samples. Without a window, it measures the stored range first. The sidebar samples a small thumbnail. [PNG export](../crates/apochromatic-image/src/encode.rs) takes the displayed pixels and stores one channel when they are opaque grayscale. The original and its metadata are left alone.

The optimized Windows development build (Rust 1.99.1, opt-level 2, debug info disabled) produced these timings in milliseconds. The first run was followed by 20 warm trials per file. Open includes file I/O, decoding, thumbnail creation and preparing the iced image handle. It excludes app startup, window creation, GPU upload and presentation. Export includes PNG encoding and the atomic file write, excluding dialogs.

| Public fixture | Dimensions | First open | Warm open median / p95 | PNG median / p95 |
|---|---:|---:|---:|---:|
| RG1_UNCR | 1841 × 1955 | 24.34 | 24.13 / 25.78 | 16.54 / 18.14 |
| RG3_UNCR | 1760 × 1760 | 21.70 | 20.61 / 21.53 | 11.22 / 11.98 |
| JPEG-LL | 256 × 1024 | 8.26 | 6.34 / 7.05 | 3.64 / 4.11 |
| CT_small | 128 × 128 | 1.92 | 0.78 / 1.25 | 3.09 / 3.63 |
| MR_small_RLE | 64 × 64 | 2.53 | 0.50 / 0.62 | 2.34 / 2.77 |
| MR_small | 64 × 64 | 1.23 | 0.51 / 0.87 | 2.49 / 2.90 |
| SC_rgb_dcmtk_ebcr_dcmd | 100 × 100 | 0.94 | 0.26 / 0.29 | 2.01 / 2.51 |

These are local observations. A separate RG1 run reached 38.44 ms open and 33.53 ms export at p95. The initial general-purpose conversion and thumbnail implementation took 44.82 ms for median RG1 open. With the final viewer displaying RG1 at 34%, Windows reported a 233.6 MiB working set and 260 MiB peak for the entire process. The equivalent PNG in a separate launch used 217.5 MiB and peaked at 244.9 MiB. Each comparison is a single observation and includes the graphics stack.

Fixtures came from [pydicom](https://github.com/pydicom/pydicom/tree/main/src/pydicom/data/test_files) and [pydicom-data](https://github.com/pydicom/pydicom-data/tree/master/data_store/data). Each exported PNG decoded back to exactly the displayed RGBA pixels. Independent pydicom 3.0.2 comparisons used modality rescale, the first window when present, otherwise full min–max scaling, and MONOCHROME1 inversion. The maximum difference was 0.5 out of 255 before reference rounding, with exact RGB agreement. The multi-frame emri_small and extended JPEG-lossy samples were rejected. These checks do not establish diagnostic accuracy. DICOM tags are omitted from exports, but identifiers burned into the pixels remain.

To repeat with the current viewer, set the PREVIEW_SAMPLE environment variable to a public single-frame .dcm file and run the following in PowerShell with the normal build prerequisites. The sample files are excluded from version control.

```powershell
$env:CARGO_PROFILE_DEV_OPT_LEVEL = "2"
$env:CARGO_PROFILE_DEV_DEBUG = "0"
cargo test --locked -p apochromatic --lib preview_and_export -- --ignored --nocapture
```

## What to build first

Start with **JPEG XL, Mermaid and single-frame DICOM**. These exercise the existing image and SVG viewers, cover three different user needs and require no new native viewer. In parallel with that product decision, the most useful technical experiment is **H.264/AAC playback in Rust**. A successful first-frame decode alone says little about sustained playback or seeking.

The [workspace](../Cargo.toml) targets Rust 1.95. The [desktop app](../crates/apochromatic/Cargo.toml) uses iced 0.14 with patched widgets and rendering. The [lockfile](../Cargo.lock) contains wgpu 27, image 0.25.10 and resvg 0.46. A library that returns pixels, SVG or structured content can work with the current UI and software fallback. Adding a second GPU stack or another UI toolkit raises build and packaging costs.

## First previews

| Priority | GitHub project | What the user could see | Work and limits |
|---|---|---|---|
| 1 | [jxl-oxide](https://github.com/tirr-c/jxl-oxide) | JPEG XL, .jxl | Low. Its [image integration](https://github.com/tirr-c/jxl-oxide/blob/main/crates/jxl-oxide/Cargo.toml) fits image 0.25. Use the image feature and Rust moxcms for color management. Start with stills. |
| 2 | [mermaid-rs-renderer](https://github.com/1jehuang/mermaid-rs-renderer) | Mermaid .mmd and .mermaid diagrams | Low. [render](https://github.com/1jehuang/mermaid-rs-renderer/blob/master/src/lib.rs) returns SVG. Disable defaults to omit CLI and PNG support, avoiding another resvg version. Check fonts, long labels and unsupported syntax. Offer source on failure. |
| 3 | [DICOM-rs](https://github.com/Enet4/dicom-rs) | X-rays and other DICOM images, including .dcm and recognizable extensionless files | Moderate. Use dicom-object and [dicom-pixeldata](https://github.com/Enet4/dicom-rs/tree/master/pixeldata) with native and image features. Show frame 0, then decode other frames on demand. |
| 4 | [psd](https://github.com/chinedufn/psd) | Photoshop .psd composite | Low for supported files. Use the stored composite via psd.rgba(). Test color modes and missing composites. Defer layer editing and PSB. |
| 5 | [image](https://github.com/image-rs/image) and [zip](https://github.com/zip-rs/zip2) | Farbfeld .ff and CBZ comics | Farbfeld needs the ff feature on the existing image dependency. For CBZ, list image entries in natural order and decompress one page at a time. Reuse the image sidebar. |

### DICOM details that affect the result

The [pixel conversion API](https://github.com/Enet4/dicom-rs/blob/master/pixeldata/src/lib.rs) exposes frame decoding, intensity windowing and MONOCHROME1 handling. Keep the original sample precision for window and level controls. Verify both grayscale polarities, signed pixels, rescale slope and intercept, and multiple frames using de-identified fixtures. Compare displayed values with a trusted reference viewer. Treat this as a read-only preview with no diagnostic validation.

The [codec features](https://github.com/Enet4/dicom-rs/blob/master/pixeldata/Cargo.toml) matter. Start with uncompressed, RLE and supported JPEG transfer syntaxes. Evaluate openjp2 for Rust JPEG 2000 separately. CharLS and GDCM introduce native dependencies. Show an explicit unsupported-compression error when needed. Keep patient tags out of logs and avoid persistent thumbnail caches for medical images.

## 3D, CAD and systems engineering

| Goal | GitHub candidates | Integration decision |
|---|---|---|
| Broad static 3D preview | [Catwalk3D](https://github.com/cmeister2/catwalk3d) and its [format coverage](https://github.com/cmeister2/catwalk3d/blob/main/docs/format-coverage.md) | Its [thumbnail function](https://github.com/cmeister2/catwalk3d/blob/main/src/thumbnail.rs) returns an RGBA image. Try STL, OBJ, 3MF, GLB, STEP, Blender, SolidWorks and LAS/LAZ. The project lists 91 extensions with varying coverage, including existing image types. It may use a saved preview. Label that separately from newly rendered geometry. The [large dependency list](https://github.com/cmeister2/catwalk3d/blob/main/Cargo.toml) and C compiler build prerequisite warrant an optional build. |
| Interactive orbit, pan and zoom | [oxideav-mesh3d](https://github.com/OxideAV/oxideav-mesh3d), [oxideav-render](https://github.com/OxideAV/oxideav-render), [oxideav-meta](https://github.com/OxideAV/oxideav-meta) | Best first interactive experiment. Select STL, OBJ and glTF/GLB readers explicitly. Cache the scene and use the CPU scanline renderer with an orbit camera. Render smaller frames during dragging, then redraw at display resolution. The [GPU package](https://github.com/OxideAV/oxideav-render-vulkan/blob/master/Cargo.toml) uses wgpu 29. |
| Lightweight model import | [mesh-loader](https://github.com/openrr/mesh-loader) and [gltf](https://github.com/gltf-rs/gltf) | STL, OBJ, COLLADA .dae and glTF/GLB. These provide geometry. Choose them if building a dedicated renderer against the app's wgpu version. |
| Engineering solids and buildings | [oxideav-step](https://github.com/OxideAV/oxideav-step), [oxideav-ifc](https://github.com/OxideAV/oxideav-ifc), [Foxtrot](https://github.com/Formlabs/foxtrot) | Test STEP AP203/214/242 and IFC through the shared scene above. Check units, curved faces, assembly transforms and missing parts. STEP annotations have limits. Foxtrot is an experimental reference viewer. |
| DWG and DXF | [acadrust](https://github.com/hakanaktt/acadrust) | Its render feature compiles drawing primitives. Adapt them to iced or SVG. Its [optional GPU dependency](https://github.com/hakanaktt/acadrust/blob/main/Cargo.toml) uses wgpu 30. Test text, blocks, layers and line weights. |
| Requirements | [reqrs](https://github.com/patdhlk/reqrs) | Read .reqif and .reqifz. Show a hierarchy and searchable ID, title and description columns. Resolve object references before adding trace links. List attachments without launching them. |
| SysML v2 and KerML | [sysml-v2-parser](https://github.com/elan8/sysml-v2-parser) | Rust 1.88 minimum. Use parse_for_editor for an outline beside the source, including partial models. A graphical view still needs layout. [Open-MBEE's toolkit](https://github.com/Open-MBEE/sysml-toolkit) offers PlantUML generation, but its [workspace](https://github.com/Open-MBEE/sysml-toolkit/blob/main/Cargo.toml) declares Rust 1.97. |
| Architecture diagrams | [spar](https://github.com/pulseengine/spar) | Resolve an AADL instance and use [spar-render](https://github.com/pulseengine/spar/tree/main/crates/spar-render) for SVG. Test models with imports and multiple roots. Its SysML v2 coverage is partial. |

**Cameo and CATIA Magic** need separate research. I found no verified Rust viewer for native .mdzip projects or faithful SysML v1 diagram reconstruction from XMI. The [similarly named mdzip project](https://github.com/mdzip-project/mdzip-core-rust) packages Markdown. An exported SVG or PDF can already show the original diagram. ReqIF provides a separate route to the requirement data.

## EPUB, Kindle and other documents

| Project | What it provides | Best use |
|---|---|---|
| [boko](https://github.com/zacharydenton/boko) | EPUB 2/3, DRM-free MOBI, AZW3 and supported KFX inputs. [Book API](https://github.com/zacharydenton/boko/blob/master/src/book.rs) offers a table of contents, chapter loading and Markdown export. | First choice for broad coverage. Disable CLI defaults. Try in-memory Markdown export for a simple reading view and measure full-book conversion separately from chapter loading. Complex CSS, pagination and illustrations need comparison. |
| [rbook](https://github.com/DevinSterling/rbook) | EPUB spine, navigation and lazy access to resources | Prefer for fast first-chapter access on large EPUBs. Needs XHTML layout or conversion. Its README describes MOBI/AZW3 as upcoming. |
| [ebook-rs](https://github.com/SV-stark/ebook-rs) | Additional ebook and document importers, including FB2, LIT, RTF, DOCX and ODT | Evaluate as a fallback with [default features disabled](https://github.com/SV-stark/ebook-rs/blob/main/Cargo.toml). Verify chapter content, images and formatting against samples before advertising support. |
| [calamine](https://github.com/tafia/calamine) | Excel XLS, XLSX, XLSB, XLSM and OpenDocument ODS | Render a virtualized cell grid with sheet tabs. Start with values. Charts, spreadsheet layout and formula recalculation require separate work. |

For strict Rust coverage, keep the ebook path above. If reusing an existing native dependency is acceptable, [mupdf-rs](https://github.com/messense/mupdf-rs) also has EPUB, CBZ and XPS features. The [current build](../crates/apochromatic-pdf/Cargo.toml) disables those defaults. The [PDF engine](../crates/apochromatic-pdf/src/mupdf_engine.rs) opens PdfDocument, so enabling features alone would still require a generic read-only Document adapter with layout support.

## Video playback

| Option | What is ready | What Apochromatic must supply |
|---|---|---|
| **Rust codecs for MP4** | [OxideAV](https://github.com/OxideAV/oxideav), [MP4](https://github.com/OxideAV/oxideav-mp4), [H.264](https://github.com/OxideAV/oxideav-h264) and [AAC](https://github.com/OxideAV/oxideav-aac). The [registry](https://github.com/OxideAV/oxideav-meta) documents selecting just mp4, h264 and aac with defaults disabled. | Prototype local H.264/AAC-LC first. Follow [oxideplay](https://github.com/OxideAV/oxideav-workspace/tree/master/crates/oxideplay) for scheduling, sound output, seeking and late-frame handling. It is a reference application. Verify the selected dependency tree and real-time speed before expanding. |
| **Player with Rust decoders** | [alhazen-core](https://github.com/alhazen-rs/alhazen-core) supplies audio sync, seeking, timed frames and Rust decoding for VP8, VP9, AV1 and ProRes among others. | Disable defaults, select native, native-aac and audio-output for local testing. The [manifest](https://github.com/alhazen-rs/alhazen-core/blob/master/Cargo.toml) enables FFmpeg CLI, HTTP and platform paths by default. Native x86-64 builds require NASM, and Linux audio needs ALSA headers. Its default CPU frames use BGRA, so swap channels for iced RGBA. |
| **Extending that player** | [Backend registry](https://github.com/alhazen-rs/alhazen-core/blob/master/src/backend.rs) and [rust_h264](https://github.com/roticv/rust_h264) or OxideAV H.264 | Test a Rust decoder adapter if the player works well for WebM. Check timestamps, codec configuration, frame reordering and seek resets. This combination is unverified. Alhazen's built-in H.264 and HEVC paths depend on platform decoders or FFmpeg. |
| **Optional native comparison** | [iced_video_player](https://github.com/jazzfool/iced_video_player) targets iced 0.14 and supplies an existing widget. | Requires GStreamer and the right plugins. Exclude from the Rust-only build. Windows Media Foundation via Alhazen is another comparison if system codecs become acceptable. |

Never collect a movie into the animated-image frame vector. Decode on a worker, maintain a small queue, coordinate presentation with audio and reuse textures. A 1920 × 1080 RGBA frame occupies about 7.9 MiB. Caching one minute at 30 fps would take about 13.9 GiB before overhead.

## Other scientific files

- [nifti-rs](https://github.com/Enet4/nifti-rs) reads NIfTI-1 brain and other volumetric data in .nii and .nii.gz. Start with one slice and a scrubber. Check orientation and scaling. Paired NIfTI .hdr files can collide with Radiance HDR.
- [fitsio-pure](https://github.com/OrbitalCommons/fitsio-pure) reads astronomy FITS files without CFITSIO. Select an image-bearing data unit, apply a display stretch and let the user step through image planes.
- [Catwalk's coverage guide](https://github.com/cmeister2/catwalk3d/blob/main/docs/format-coverage.md) also lists subsets of VTK, NRRD, MetaImage, Exodus II and NetCDF. Test these as static previews before investing in full scientific viewers.

## How to compare the candidates

1. **Route by content.** Extend [filetype.rs](../crates/apochromatic/src/filetype.rs) before its generic text fallback and [app.rs](../crates/apochromatic/src/app.rs) for dispatch. Check ZIP contents for EPUB, CBZ, ReqIFZ and 3MF. Avoid claiming every .ts file as video or every .obj file as a mesh.
2. **Keep previews read-only.** Reuse the [image display](../crates/apochromatic/src/image/window.rs) or [Markdown view](../crates/apochromatic/src/markdown.rs) without inheriting autosave. Bound expanded archive bytes, image dimensions and triangle counts. Keep embedded resources local and cancel stale work when users switch files.
3. **Measure the same release build on the same machine.** Compare against the unchanged app. Record clean build time, packaged size, new native prerequisites, peak memory and milliseconds from Open to first usable content. Separate cold launches from 20 warm opens and report median and p95. Check the output against a reference before ranking speed.
4. **Test real interaction.** Use de-identified grayscale DICOM, a large illustrated EPUB, a DRM-free Kindle book, a nested ReqIFZ, a multi-part STEP and a textured GLB. Measure window adjustments, chapter jumps and orbit responsiveness. For 1080p30 MP4 H.264/AAC and WebM VP9/Opus, record first frame, seek delay, dropped frames, CPU use and audio drift over five minutes. Include malformed inputs and unsupported codecs.

The existing [plan](PLAN.md) excludes audio, video and some Markdown features. Treat standalone preview experiments and embedded Markdown behavior as separate decisions. No feature listed here changes the shipping support matrix.
