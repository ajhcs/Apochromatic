# 0006: 3D models, scans and signals

Status: accepted as a direction, 2026-12-21. Nothing here is built yet. Library
choices marked "trial" depend on a measured trial.

## Context

Models, medical scans, recordings, simulations and molecules come in more than
fifty file formats. Pages, rows and text cannot show them. The projects that
show them well are mostly a browser page (NiiVue, Cornerstone3D, Viv, Mol*,
CesiumJS, OpenCap Visualizer), a server with a browser page (Strata), a large
C++ toolkit (F3D, on VTK) or an application on a game engine (monster-step-viewer,
on Bevy). Any of them inside Apochromatic would bring a second graphics stack.

## Decision

Three new windows, and one addition to the picture window. A format is a reader
that feeds one of them, as in [ADR 0005](0005-more-formats.md).

| Window | Shows | Reader gives |
|---|---|---|
| Scene | Meshes, solids, lines, points, with parts and time steps | Triangles, lines and points in parts, materials, a tree, times |
| Volume | Scans: three slice planes with one shared crosshair, brightness and contrast; 3D second | A grid of samples, its spacing and its orientation |
| Signal | Channels over time | Samples of a channel for a time range, at a given detail |
| Picture, in tiles | Whole slides and telescope pictures too large to decode | One tile at one level |

- **Drawing** uses iced's shader widget on the wgpu device the app already has,
  as the magnifier does. No Bevy, no VTK, no web view, no second wgpu.
- **Without a GPU** (tiny-skia) slices, tiles and signals must work fully. A
  scene is drawn on the CPU at reduced size, or says that it needs a GPU.
- **First picture first.** A scene shows its box and the parts read so far; a
  volume shows the middle slice before the rest is unpacked; a signal draws
  minimum and maximum per pixel column. Target: something true on screen within
  100 ms, and dragging at the display's rate on integrated graphics.
- **Memory is bounded** by what is seen. Volumes keep their stored sample type;
  tiles and signal blocks live in a cache with a fixed size.
- **Truth.** Sample precision, orientation, units and gaps in recordings are
  kept. If a file does not state its orientation, the window says so and does
  not guess. This is a viewer, not a diagnostic device.
- **Linked files** (`.mtl`, `.bin`, textures, `.raw`, USD layers) are read from
  the file's own folder and below, never from the network.
- **Read only**, and no thumbnails of medical files are stored.

## Order

Each step is useful alone. Later steps reuse earlier windows.

1. **Pictures and signals.** DICOM with many frames and as a series, `.dicom`;
   FITS; Aperio SVS and OME-TIFF in tiles; EDF and BDF.
2. **Volumes.** NIfTI, NRRD, MetaImage, MGH/MGZ, DICOM series, OME-Zarr.
3. **Meshes.** STL, OBJ, PLY, glTF, 3MF, AMF, COLLADA, 3DS, FBX, VRML, DXF; and
   as surfaces and lines GIFTI, TRK and TCK. The parts of Slicer scenes.
4. **Things that move.** VTK files, Exodus, Alembic; motion capture (C3D, TRC,
   MOT with OSIM).
5. **Solids and scenes from parts.** STEP, IGES, BREP, FreeCAD, IFC; USD.
6. **Molecules.** PDB, mmCIF, BinaryCIF; trajectories XTC, DCD, TRR.

Not planned: globes and map tiles (CesiumJS), which need a network service;
training Gaussian splats (Brush). Showing finished splats and Rerun recordings
can be looked at again once the scene window exists.

## Libraries and references

All licences below were read on 2026-12-21 from the repository or crates.io.
Read again before code is taken, and credit it in THIRD-PARTY.md.

| Project | Licence | Use |
|---|---|---|
| dicom-rs | MIT or Apache-2.0 | Used already; add series and frames |
| edf-rs, c3dio, nifti-rs, fitsio-pure | Apache-2.0, some also MIT | Reference or dependency, by size and speed |
| ufbx | MIT or Unlicense | FBX (C, one file); trial |
| gltf, tobj, dxf | MIT and/or Apache-2.0 | Trial against a small reader of our own |
| hdf5-reader, netcdf-reader | MIT or Apache-2.0 | Exodus; trial |
| openusd | MIT | USD; trial for composition and size |
| truck, monstertruck | Apache-2.0 | STEP; trial, see below |
| NiiVue | BSD-2-Clause | How slices and volumes are drawn and oriented |
| Strata, Cornerstone3D, Viv, Mol* | MIT | Technique: ray marching, slice tools, tiles, ribbons and spheres |
| F3D | BSD-3-Clause | What a good default view is: camera, light, grid |
| OpenCap Visualizer, Rerun, CDViewer | Apache-2.0 (Rerun also MIT) | Time lines, muscle models, disc layout |
| OpenCascade | LGPL-2.1 | Reference results only: a large C++ build |

**STEP is the main risk.** Turning trimmed curved surfaces into triangles without
holes is what OpenCascade has decades of work in, and the Rust kernels are young.
Before step 5 a trial opens every STEP and IGES test file and counts missing
faces, open edges, time and memory. If too many fail, the choices are our own
surface mesher over a STEP reader, or OpenCascade as an optional download.

## Consequences

- One camera, one crosshair, one time line and one set of gestures for every
  format, in the app's own design.
- Installer growth is set per step: at most 5 MB for steps 1 to 3 together.
- `docs/PLAN.md` and the format list in the README change with each step, not
  before it ships.
