# Vendored dependencies

## scramble-ui 0.1.0

A copy of [scramble-ui](https://github.com/scrambletools/scramble-ui) with this app's flat look: neutral greys, one fill for each state of a control, and no motion in the controls. The colors are in `src/scheme.rs` and the fills in `src/style.rs`. `src/motion.rs` keeps the spring that documents glide on, and rounds lengths to whole pixels of the screen (`snap`, `snap_up`). A drop-down's menu keeps 8 px from the window's edge (`src/dropdown.rs`). The contrast test is `crates/apochromatic/src/app/bar_contrast_test.rs`.

The icons are this app's own drawings instead of Material Symbols, so the two icon fonts are gone. `src/icon.rs` holds the drawings as path data and `src/symbol.rs` reads and paints them. `cargo test --bin Apochromatic icon_sheet -- --ignored` draws them all on a sheet.

PDF contents rows in `src/component.rs` keep the regular button and its
keyboard focus. Their fixed height lets layout skip shaping titles until
they enter the visible part of the sidebar. The text operation remains
available even for a title that has never been drawn.

Both the app and scramble-ui enable iced's defaults except
`linux-theme-detection`, which pulls in zbus 5 through mundy. The app reads
the initial color scheme and watches for changes in `crates/apochromatic/src/portal.rs` using
the same ashpd and zbus 6 as the other desktop settings in `src/desktop.rs`.

## iced_wgpu 0.14.0

The local copy preserves the Scramble UI patches to iced. What this app adds is listed under the iced sections below. See the two MIT licenses in the vendored directory.

## smithay-clipboard 0.7.3

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`. License: MIT (see `smithay-clipboard/LICENSE`).

**Why:** winit 0.30 has no file drag and drop on Wayland, and Hyprland
delivers drag events only to the first `wl_data_device` a client creates.
iced's clipboard creates that device, so a second device in Apochromatic would
never see a drag.

**Change:** `src/dnd.rs` is new, and `src/state.rs` (whose drag hooks are
empty upstream) now handles drag and drop both ways, reported to a handler
installed with `smithay_clipboard::dnd::set_drag_handler`:

- Drops: drags offering any of the types given to `set_accepted_mimes`
  (a trailing `*` matches by prefix, for Chromium's
  `application/octet-stream;name="…"` file contents) are accepted in the
  most preferred one, with copy or move (move while
  `set_prefer_move` says the user holds Shift). On drop the data is read
  and reported as `DragEvent::Dropped` with its type and action, before
  the offer is finished.
- Drags: `dnd::start_drag` starts a drag from the surface where the
  pointer button is held (the press serial is tracked from the worker's
  own pointer), offering each given type with its bytes and an optional
  icon drawn into a `wl_shm` buffer on its own surface (`wl_compositor`
  and `wl_shm` are bound for this). `DragEvent::SourceEnded` reports the
  outcome.
- Hyprland sends no `action` events, so when none arrives the Shift key
  decides between copy and move on both sides.

**Change:** `src/lib.rs` shares one worker among all `Clipboard`s on a
display, and dropping them no longer stops it; `smithay_clipboard::shutdown`
does, and Apochromatic calls it just before exiting, while the Wayland connection
is still open.

**Why:** iced makes a clipboard per window and drops it with the window.
When Apochromatic replaced its start window with a document window, the worker
released its data devices just as Hyprland sent them a new selection
offer. libwayland discards events for destroyed objects without taking
the server-allocated ids they carry, so the next offer's id left a gap in
its object map ("not a valid new object id"), and the connection, and
Apochromatic, ended.

Clipboard behaviour is otherwise unchanged. The full diff is
`smithay-clipboard-dnd.patch` (`diff -ruN` of `src/` against the crates.io
release).

**Updating:** when iced moves to a newer smithay-clipboard, re-apply the
patch to that version, or drop the vendored copy if upstream has an
equivalent drag API.

## iced_widget

Patched for right to left text input and pick lists; the copy lives
in [scramble-ui](https://github.com/scrambletools/scramble-ui), with its
notes in its `vendor/PATCHES.md`. The root `Cargo.toml` patches it from
the same scramble-ui commit Apochromatic depends on, so they move together.

## iced_graphics 0.14.0

Copied from the same scramble-ui commit, with that project's patches for
right to left text. License: MIT (see its `LICENSE`).

**Why:** the text editor shaped every line of a file as it was opened, then
laid all of them out again at the size of the window: a 6 MB text took 2 GB
of memory and many seconds.

**Change:** `src/text/editor.rs`, marked `Apochromatic:`:

- The lines of a new editor are made without shaping any, without copying the
  whole text and without holding the font system.
- An update sets the size and the metrics in one step, as either alone lays
  out lines out of view.
- A move or scroll over many screens goes there without laying out all it
  passes, and lines far out of view are let go again.
- The selection is worked out for the lines in view.
- A selection of whole lines (`Action::SelectLine`) shows its last line, or an
  empty one, as wide as the text, and takes in the lines already selected.
  Vim's visual line mode selects so.
- A line over 128 KB is held in parts, whose ending is `LineEnding::None`.
  Copying joins them, and the source editor makes such a text read only.

**Updating:** copy the crate again from the new scramble-ui commit and make
the changes marked `Apochromatic:`.

Also for starting quickly, see docs/PREVIEW-PERFORMANCE.md:

- `iced_graphics/src/render_budget.rs` contains the frame and resize policies.
  The latter reclaims at least 262,144 pixels after a drop of at least a
  third. `iced_wgpu/src/triangle/msaa.rs` tracks live viewports so smaller
  windows can share an existing attachment. The sample count stays the same.
- `iced_wgpu/src/window/compositor.rs` rejects CPU adapters before device
  creation on the automatic hardware path. Explicit `wgpu` still permits them.
- `iced_graphics/src/geometry/cache.rs`: `forget_all` has every geometry
  cache drawn again, for a window that changes its renderer.
- `iced_graphics/src/text.rs` and `iced_wgpu/src/window/compositor.rs`: log
  lines with the target `startup`.
- `iced_graphics/src/text.rs`: a font that is part of the program is read
  where it is, not from a copy in memory.
- `iced_graphics/src/text.rs`: `visible_bounds` of a `fill_text` that is
  centered or ends at its place lies about that place. The CPU renderer left
  part of such a text as it was when it changed.
- `iced_graphics/src/viewport.rs`: `latest_scale` tells the scale of a window
  that has just opened without a round through the event loop.
- `iced_wgpu/src/window/compositor.rs`: Windows tries Direct3D 12 alone, then
  Vulkan alone, before all backends, and lists adapters only for a logger that
  wants them. Direct3D gives its memory back when the last document closes;
  NVIDIA's Vulkan driver stays in the process with 20 MB and more.
- `iced_wgpu/src/image/cache.rs`: the upload thread frees its buffers when
  it has nothing left to upload.

For holding less memory, with the copy of cosmic-text below:

- `iced_graphics/src/text/editor.rs` shares the font settings among lines
  when changing the editor font or highlighting text.
- `iced_graphics/src/text.rs`: on Windows the installed fonts are listed once
  text needs one. `read_installed` reads them ahead without holding the font
  system, and `FontSystem::installed` is the list with all of them; code that
  looks a font up uses it instead of `raw().db()`. Which families need their
  italics slanted is noted as fonts are added, and asking about a family that
  is not known yet reads the installed fonts first.

## cosmic-text 0.15.0

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`. License: MIT or Apache-2.0 (see both in `cosmic-text/`).

**Why:** it lists every installed font before the first text is shaped, which
took a third of the time to the first frame, though the start window needs
none of them.

**Change**, marked `Apochromatic:` in the source:

- `src/attrs.rs`, `src/buffer.rs` and `src/shape.rs` let lines share styles.
  Editing the spans of one line leaves the others alone.
- `src/buffer_line.rs` allocates its shape, layout and metadata storage
  when one of them is needed. Unseen lines in the editor stay small.
- `src/font/system.rs`: `FontSystem::new_listing_later` starts with the given
  fonts alone. The installed ones are added when text asks for a family, or a
  weight of one, that is not among them. Fonts keep their IDs, so text laid
  out before stays right. `new` and `new_with_fonts` are as before.
- `src/shape.rs`: they are also added when a character is missing from the
  font of a run, which is then shaped again.
- `src/font/system.rs`, `src/font/fallback/mod.rs`: the installed fonts still
  come first where several fonts would do, as when they were listed first.
- Medium weight of a bundled family counts as there on Windows, as no common
  fallback of Windows has it. A new fallback list has to be checked for that.
- The tests, benchmarks and sample fonts are left out.

One thing differs: where a font of the same family as a bundled one is also
installed, the bundled one is used.

`crates/apochromatic/tests/installed_fonts.rs` compares both ways of listing.

**Updating:** copy the crate again and make the changes marked
`Apochromatic:`. Drop the copy if cosmic-text comes to list fonts late.

## iced_renderer 0.14.0

Windows and Linux (X11 and Wayland) start each window with Tiny Skia
when the user leaves `ICED_BACKEND` unset. Document widgets mark a frame
eligible for acceleration with `Renderer::want_primary`. The paired
compositor in `src/fallback.rs` measures software presentation per window.
One paint of at least 8 ms starts the graphics thread in `src/warming.rs` at
once while the user scrolls or zooms, which `scramble-ui/src/smooth.rs`
reports. A single Page Up or Page Down jumps directly to the destination.
Only auto-repeat on those keys asks for the one-frame threshold.
Otherwise it takes four consecutive slow paints with gaps of at most
80 ms. Frames that change nothing are not counted. A static document, or one
that is quick to paint, can remain on the CPU indefinitely. The window switches
once the new renderer holds its pictures. The last user releases the
compositor. Failed hardware requests leave the software renderer active.

On Windows, software frames that follow each other are kept to the refresh
rate of the window's display (`Pace` in `iced_graphics/src/render_budget.rs`).
Presenting on the CPU does not wait for the display, so a glide drew
thousands of frames a second and kept a core busy. The first six in a row
go unpaced, as waiting while a document opens held up its pages.

On Linux the graphics worker checks for a device the current process can
read and write before loading the graphics libraries. The check in
`iced_graphics/src/render_budget.rs` uses rustix to account for effective
credentials and ACLs. An inconclusive scan still allows driver validation.
This check applies only to automatic acceleration. Explicit wgpu selection
continues to support software adapters and unusual device layouts.

**Updating:** drop the copy if iced comes to do this itself.

## iced_tiny_skia 0.14.1

The crates.io release with these changes, marked `Apochromatic:` in the source:

- `src/raster.rs` validates decoded RGBA pixels when explicitly allocated and
  caches them only in windows that draw them. iced sends the allocation to
  the first open window even when a different window will show the image.
  An idle window could keep other windows' image previews until its next paint.
- `src/layer.rs` repaints text at both its previous and current positions
  when the group transform changes. Inserting **Copy marks** before a toolbar
  icon used to put the label's repaint area outside the window.
- `src/window/compositor.rs` replaces oversized Linux softbuffer surfaces
  after a substantial shrink, keeping the old surface until resize succeeds.
- `src/engine.rs`: a shadow is worked out only for the part being drawn and
  not under an opaque quad. It used to be drawn over the whole window for
  each damaged part, which left dark rectangles over PDF pages.
- `src/engine.rs`, `src/text.rs`: text drawn with `fill_text` is cut off at
  its clip bounds, as on the GPU. The last row of a sheet reached over the
  bar below.
- `src/blit.rs` (new), `src/raster.rs`: upright, opaque pictures go to whole
  pixels as on the GPU, on several threads.
- `src/engine.rs`: that shadow is worked out only around what the quad covers,
  as looking at every pixel under a page took 80 ms. Large plain rectangles
  are filled directly. Every upright picture takes the way of `src/blit.rs`,
  whether it asks for whole pixels or not.
- `src/blit.rs`, `src/raster.rs`: opaque pictures are taken over a row at a
  time when they are drawn in their own size. For aligned opaque pictures
  the upright path shares the original RGBA pixels, swapping red and blue
  as it writes to the window. Transformed pictures still use tiny-skia's
  premultiplied pixmap.
- `src/text.rs`: glyphs without a picture, such as spaces, are remembered.
  They were looked up again each time they were drawn, which in the hinted
  fonts of a spreadsheet took most of a frame.
- `src/window/compositor.rs`: log lines with the target `startup`.
- `src/window/screen.rs` (new), `src/window/compositor.rs`: on Windows no
  pixels are kept between frames, as Windows holds what a window shows. Each
  frame draws the changed parts, and those Windows says it lost, into fresh
  memory and hands over only them. That was 5 bytes for each pixel of every
  window. Other systems still use softbuffer, which Windows no longer needs.
  What Windows loses while a frame is drawn is painted right after it: winit
  then marks the whole window as painted, and such a part stayed black or old.
- `src/engine.rs`: the clip mask (`ClipMask`) clears only the part it had set,
  not all of it for every layer.
- `src/lib.rs`: the parts to draw are given in whole pixels.
- `src/engine.rs`, `src/layer.rs`: the shadow of something that moved is drawn
  again, and one next to a part being drawn is no longer wiped out of it.
- `src/scroll.rs` (new), `src/window/`: a scrolled frame moves the pixels that
  are there and paints the rest. What is drawn in an area is compared with the
  last frame's moved by whole pixels; all that is not the same is painted where
  it was and where it is, so a wrong guess at the distance costs time only. On
  Windows the pixels move inside the window (`BitBlt`, in strips that do not lie
  over where they come from: otherwise frames at times waited 50 ms for the
  graphics card), if they can be read back from it, and no copy is kept;
  elsewhere in softbuffer's buffer, from whichever frame it holds. When little
  is saved, `changed` decides as before.
- `src/window/compositor.rs`: on macOS, where softbuffer's buffers are new each
  time, a copy of the last frame is kept (`Kept`), 4 bytes for each pixel of the
  window: 33 MB at 3840x2160. The frame is made there and copied over.
- `src/grid.rs` (new), `src/engine.rs`, `src/text.rs`, `src/blit.rs`: shapes and
  texts are placed on 64ths of a physical pixel, clips on whole ones as on the
  GPU, and curves become lines beside the corner of their shape. So something
  moved by whole pixels comes out the same to the last bit, wherever it is.
- `src/engine.rs` (`fill_path`): a quad that crosses its clip is drawn without a
  mask, on a copy of the pixels there and a few around them. tiny-skia went over
  all of it for each part, about 4 ms of a 4K window for the frame around it,
  and rounds soft edges another way with a mask. What is drawn on a canvas does
  use the mask, with a way of mixing (`alike`) that rounds as without one.
- `src/engine.rs`, `src/text.rs`: letters reaching out of the box of their text
  are cut off at the part being drawn and not drawn twice beside it.
- `src/engine.rs`, `src/flat.rs` (new), `src/text.rs`: a clip is a rectangle of
  whole pixels. Glyphs are cut to it and mixed directly, and `ClipMask` is
  written only where a canvas shape, an SVG or a turned or faded picture
  crosses the clip. Each layer used to fill and wipe the mask as far as it
  reached. A glyph that begins left of or above the window no longer has its
  last column or row drawn twice, as tiny-skia does: that depended on where
  the window is.
- `src/raster.rs`: a faded or turned picture lies just where it belongs. Its
  place was cut down to whole pixels of the picture, up to several of the window
  for an enlarged one, and could reach out of the part being drawn.
- `src/reference.rs`, `src/scenes.rs` (new): tests compare random frames drawn
  with the shortcuts of this copy, by tiny-skia alone, and in parts. They have
  to be the same to the last bit, and one level of a color with gradients, which
  tiny-skia works out from rounded places.
- `src/flat.rs`, `src/engine.rs`, `src/lib.rs`: a quad without round corners
  is filled a row at a time, with the coverage and the mixing of tiny-skia
  worked out once for each of its at most three kinds of columns and rows.
- `src/engine.rs` (`Shade`): rows and pixels of a shadow that are alike are
  worked out once.
- `src/engine.rs` (`look_ahead`), `src/flat.rs` (`Hidden`), `src/raster.rs`,
  `src/blit.rs`: of a large rectangle only what no later opaque rectangle or
  picture covers is drawn, such as the ground around the pages of a
  document. Pictures know whether they are opaque.
- `src/lib.rs`, `src/engine.rs`: where damaged parts overlap, rectangles and
  pictures of the earlier part are not drawn, as the later one wipes them.

## winit 0.30.13

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`. License: Apache-2.0 (see `LICENSE`).

**Why:** two things winit, under iced, receives from the system but
keeps to itself:

- the keyboard layout in use on Linux, which sets the side an empty text
  field starts on (X11 and Wayland tell every client which of the
  keymap's layouts is active);
- the files macOS asks the app to open. Finder, the Dock and `open`
  hand a Mac app its files through the application delegate's
  `application:openURLs:`, not as arguments, and winit owns the
  delegate;
- drags over a window on macOS, of which winit takes only file names;
- a size a window takes at once on Wayland, which winit returns but does
  not report as `Resized`;
- a size the compositor gives a window on Wayland, which winit draws only
  after the callback for the window's last frame;
- and on macOS it gets in the way of a menu bar (see the last two
  changes).

**Changes:**

- `src/platform_impl/linux/common/xkb/state.rs`: the XKB state keeps the
  keymap it was made from, and whenever the active layout changes (and
  when the state is made) it looks up what that layout types on the
  three letter rows.
- `src/platform/keyboard_layout.rs` (new): `letters()` returns those
  letters. Apochromatic tells the layout's direction from their script
  (`crates/apochromatic/src/input.rs`), so it needs no list of layout names.
- `src/platform_impl/linux/wayland/window/mod.rs` and
  `event_loop/mod.rs`: when `request_inner_size` changes a floating
  window's size at once, the window is flagged, and the event loop sends
  `Resized` with the new size before the window's next redraw, as it
  does after the compositor configures the window. iced throws away the
  size `request_inner_size` returns and draws at the size `Resized` gave
  it, so a window Apochromatic resized, through `set_window` or to fit the
  monitor, showed its old frame stretched to the new size (seen under
  labwc on Raspberry Pi OS).
- `src/platform_impl/linux/wayland/event_loop/mod.rs`: a window the
  compositor has just resized redraws at once, without waiting for the
  callback of its last frame. Hyprland moves an edge being dragged at
  once and shows the window's last frame against it until a frame at the
  new size comes, so the toolbar's far end jumped back and forth; the
  wait held that frame back by up to a refresh. The driver would hold it
  back in FIFO mode too, so scramble-ui's iced_wgpu presents in mailbox
  mode on Wayland.
- `src/platform_impl/macos/app_state.rs`: the application delegate
  implements `application:openURLs:` and hands the file paths to
  `src/platform/open_files.rs` (new), which keeps them until Apochromatic sets a
  handler; `Cargo.toml` adds the `NSURL` feature it needs.
- `src/platform_impl/macos/window_delegate.rs`: the window's dragging
  destination methods (and `draggingUpdated:`, which it adds) hand the
  `NSWindow` and the `NSDraggingInfo` to a hook in
  `src/platform/drag_drop.rs` (new) when Apochromatic has set one, and return
  its drag operation; without a hook they behave as before. Apochromatic reads
  the drag's pasteboard with its own bindings (`crates/apochromatic/src/dnd_macos.rs`).
- `src/platform/mod.rs`: the new modules.
- `src/platform_impl/macos/app_state.rs`: winit's default menu goes up
  only when the application has none, since iced starts Apochromatic, which puts
  up its menu bar, before winit's launch handler runs.
- `src/platform_impl/macos/view.rs`: the view answers `cut:`, `copy:`,
  `paste:` and `selectAll:` from the menu bar by handing the application
  the Command key press, the one that chose the item or, when it was
  chosen with the mouse, one made for it; without this, the menu's key
  equivalents would keep those keys from Apochromatic's text fields.
- `src/platform_impl/macos/window_delegate.rs` and `view.rs`: a new
  cursor is also set straight away when the pointer is over the view.
  winit sets it through cursor rects alone, which AppKit applies only
  when the mouse moves and not while a button is held, so a cursor Apochromatic
  sets on a key press or as a drag starts waited for the pointer to
  move.
- `src/platform_impl/macos/window_delegate.rs`: each window also
  watches the application's `effectiveAppearance`, which follows the
  system. iced sets every window's appearance to the app's theme, and
  winit ignored appearance changes of such windows, so a switch between
  light and dark in System Settings never reached an app following the
  system.
- `src/window.rs`: `set_cursor` shows the standard arrow for
  `CursorIcon::Pointer`, `CursorIcon::Grab` and `CursorIcon::Grabbing`.
  Apochromatic uses no hand cursors, and iced's own widgets, such as buttons,
  checkboxes, menus and sliders, ask for them; this one place catches
  them all, on every system.
- `src/platform_impl/windows/hidden.rs` (new), and its uses in `window.rs`,
  `window_state.rs` and `event_loop.rs`: while `APOCHROMATIC_HIDDEN` is set,
  no window is shown or focused, so that the app can be measured without
  disturbing whoever uses the computer. Redraws are posted as messages, as
  Windows paints no hidden window.
- `src/platform_impl/windows/event_loop.rs`: a paint put off for later names
  the whole window, as Windows forgets which part it was for and the CPU
  renderer asks for that part.
- `src/platform_impl/windows/event_loop.rs`: the window that carries the
  event loop's own messages no longer closes when it is asked to. An
  installer and `taskkill` ask every window of an app, and an app that goes
  on without a window, or asks about unsaved work first, was then deaf to
  its own events. And the loop no longer waits for one more message once the
  app has decided to exit: with no window open none may come, and quitting
  from the tray hung.

The full diff is `winit.patch` (`diff -ruN` of `src/` and `Cargo.toml`
against the crates.io release).

**Updating:** when iced moves to a newer winit, re-apply the patch to that
version, or drop the copy if winit comes to expose both.

## rustybuzz 0.20.1

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`, so `usvg` uses it too. License: MIT (see `rustybuzz/LICENSE`).

**Why:** its authors no longer maintain it
([RUSTSEC-2026-0206](https://rustsec.org/advisories/RUSTSEC-2026-0206)).
It shapes text with fonts that come inside files, so it has to take
whatever a file holds.

**Change:**

- A context, ligature or reverse chain rule whose tables lie outside the
  font matches nothing (`src/hb/ot_layout_gsubgpos.rs`,
  `src/hb/ot/layout/GSUB/`); it panicked.
- An Indic syllable of more than 255 letters wraps its count, as HarfBuzz
  does (`src/hb/ot_shaper_indic.rs`); it panicked, with any text of that
  kind and a sound font.
- A glyph range listed backwards (`src/hb/set_digest.rs`) and extreme
  heights and boxes (`src/hb/face.rs`) no longer overflow. A feature value
  too large for Apple's tables is left out (`src/hb/aat_map.rs`).
- The `wasm-shaper` feature, which ran programs inside fonts, is gone with
  its dependency, and so are the examples.
- The test that all Unicode tables have one version is gone: the crates
  they come from are updated on their own.

`crates/apochromatic-fonts/tests/shaping.rs` covers the panics. When the
copy was made, it shaped 84,528 samples with 564 fonts exactly as 0.20.1
does.

**Updating:** nothing more is expected upstream. Its successor is
[harfrust](https://github.com/harfbuzz/harfrust), which the interface's text
already uses; drop the copy when `usvg` and `apochromatic-fonts` move to it.

## encoding 0.2.33

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`, so `dicom-encoding` uses it too. License: MIT (see
`encoding/LICENSE.txt` and `encoding/AUTHORS.txt`). Its tables are still the
`encoding-index-*` crates, which are data only.

**Why:** its author no longer maintains it
([RUSTSEC-2021-0153](https://rustsec.org/advisories/RUSTSEC-2021-0153)). It
reads text in older character sets, in tables, datasets and DICOM files.

**Change:**

- No unsafe code: letters and text are checked as they are made
  (`src/util.rs`, `src/codec/ascii.rs`, `src/codec/utf_8.rs`), and
  `src/lib.rs` forbids it from now on. A UTF-8 letter that arrives in two
  pieces is written as one.
- The 2021 edition, through `cargo fix`.
- The benchmarks, which needed nightly Rust, and the sample texts they read
  are gone, so the tests run on stable Rust. A test compares the UTF-8
  decoder with Rust's own.

When the copy was made, all its 44 encodings read 31.9 million samples
exactly as 0.2.33 does.

**Updating:** nothing more is expected upstream.
