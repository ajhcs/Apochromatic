# Vendored dependencies

## liquid-rust 0.2.6

Vendored from [al1h3n/liquid-rust](https://github.com/al1h3n/liquid-rust/tree/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4) under MIT or Apache-2.0. The renderer and WGSL shaders use iced’s wgpu 27 device and the workspace’s glam 0.25. The local copy omits the standalone examples and their development dependencies. The welcome screen caches a composite until its geometry or theme changes. The UI library uses native iced drawing and adapts the same lighting and spring math to document controls.

**Change:** `Material` has a `floor` and a `ceiling` for the luminance of the blurred backdrop, which `src/renderer.rs` passes on in two unused values of `light_b` and `legible` in `src/shaders/glass.wgsl` applies per pixel. The presets leave both off, so their pictures stay the same.

**Why:** dark icons on a light bar could not be read over a dark photo, nor light ones on a dark bar over a white page. A backdrop inside the limits is not touched. Outside them it approaches the limit along a smooth curve, so nothing jumps while the page scrolls.

## scramble-ui 0.1.0

A copy of [scramble-ui](https://github.com/scrambletools/scramble-ui) with this app's glass look.

**Change:** `src/legible.rs` (new) works out the limits from the scheme and from how much of the bar's color covers the backdrop, for 4.5:1 with `on_surface_variant`. `src/refract.rs` gives them to the glass of docked and floating bars. The software renderer and GPUs that cannot copy the surface have no backdrop to limit, so there the bar gets more of its own color. `src/component.rs` keeps the opacity of bars in one function, `bar_opacity`. The test is `crates/prev/src/app/bar_contrast_test.rs`, which can also write captures.

The icons are this app's own drawings instead of Material Symbols, so the two icon fonts are gone. `src/icon.rs` holds the drawings as path data and `src/symbol.rs` reads and paints them. `cargo test --bin Apochromatic icon_sheet -- --ignored` draws them all on a sheet.

## iced_wgpu 0.14.0

The local copy preserves the Scramble UI patches to iced and asks the swapchain for copy access where supported. The optional flags let Apochromatic capture the document underneath an iced toolbar, composite a frosted version with liquid-rust, and magnify just the activated controls after painting the glyphs. These copies remain on the GPU. Unsupported surfaces retain the translucent toolbar. See the two MIT licenses in the vendored directory.

## smithay-clipboard 0.7.3

Copied from crates.io and wired in with `[patch.crates-io]` in the root
`Cargo.toml`. License: MIT (see `smithay-clipboard/LICENSE`).

**Why:** winit 0.30 has no file drag and drop on Wayland, and Hyprland
delivers drag events only to the first `wl_data_device` a client creates.
iced's clipboard creates that device, so a second device in prev would never
see a drag.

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
does, and prev calls it just before exiting, while the Wayland connection
is still open.

**Why:** iced makes a clipboard per window and drops it with the window.
When prev replaced its start window with a document window, the worker
released its data devices just as Hyprland sent them a new selection
offer. libwayland discards events for destroyed objects without taking
the server-allocated ids they carry, so the next offer's id left a gap in
its object map ("not a valid new object id"), and the connection, and
prev, ended.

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
the same scramble-ui commit prev depends on, so they move together.

## iced_graphics 0.14.0

Copied from the same scramble-ui commit, with that project's patches for
right to left text. License: MIT (see its `LICENSE`).

**Why:** the text editor shaped every line of a file as it was opened, then
laid all of them out again at the size of the window: a 6 MB text took 2 GB
of memory and many seconds.

**Change:** `src/text/editor.rs`, marked `prev:`:

- The lines of a new editor are made without shaping any, without copying the
  whole text and without holding the font system.
- An update sets the size and the metrics in one step, as either alone lays
  out lines out of view.
- A move or scroll over many screens goes there without laying out all it
  passes, and lines far out of view are let go again.
- The selection is worked out for the lines in view.
- A line over 128 KB is held in parts, whose ending is `LineEnding::None`.
  Copying joins them, and the source editor makes such a text read only.

**Updating:** copy the crate again from the new scramble-ui commit and make
the changes marked `prev:`.

Also for starting quickly, see docs/PREVIEW-PERFORMANCE.md:

- `iced_graphics/src/geometry/cache.rs`: `forget_all` has every geometry
  cache drawn again, for a window that changes its renderer.
- `iced_graphics/src/text.rs` and `iced_wgpu/src/window/compositor.rs`: log
  lines with the target `startup`.
- `iced_wgpu/src/window/compositor.rs`: Windows tries Vulkan alone before
  all backends, and lists adapters only for a logger that wants them.
- `iced_wgpu/src/image/cache.rs`: the upload thread frees its buffers when
  it has nothing left to upload.

## iced_renderer 0.14.0

The crates.io release with one change, marked `prev:` in the source. On
Windows, when no renderer is asked for with `ICED_BACKEND`, the secondary
renderer (tiny-skia) draws from the first frame while the primary compositor
(wgpu) is made on a thread of its own. Each window moves over once the GPU
holds the pictures it shows. If the GPU fails, the secondary renderer stays.
Other systems start as before.

- `src/warming.rs` (new): the thread, and the pictures a window needs.
- `src/fallback.rs`: the `Paired` compositor and the move in `present`.

**Updating:** drop the copy if iced comes to do this itself.

## iced_tiny_skia 0.14.1

The crates.io release with these changes, marked `prev:` in the source:

- `src/engine.rs`: a shadow is worked out only for the part being drawn and
  not under an opaque quad. It used to be drawn over the whole window for
  each damaged part, which left dark rectangles over PDF pages.
- `src/blit.rs` (new), `src/raster.rs`: upright, opaque pictures go to whole
  pixels as on the GPU, on several threads.
- `src/window/compositor.rs`: log lines with the target `startup`.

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
  letters. prev tells the layout's direction from their script
  (`crates/prev/src/input.rs`), so it needs no list of layout names.
- `src/platform_impl/linux/wayland/window/mod.rs` and
  `event_loop/mod.rs`: when `request_inner_size` changes a floating
  window's size at once, the window is flagged, and the event loop sends
  `Resized` with the new size before the window's next redraw, as it
  does after the compositor configures the window. iced throws away the
  size `request_inner_size` returns and draws at the size `Resized` gave
  it, so a window prev resized, through `set_window` or to fit the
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
  `src/platform/open_files.rs` (new), which keeps them until prev sets a
  handler; `Cargo.toml` adds the `NSURL` feature it needs.
- `src/platform_impl/macos/window_delegate.rs`: the window's dragging
  destination methods (and `draggingUpdated:`, which it adds) hand the
  `NSWindow` and the `NSDraggingInfo` to a hook in
  `src/platform/drag_drop.rs` (new) when prev has set one, and return
  its drag operation; without a hook they behave as before. prev reads
  the drag's pasteboard with its own bindings (`crates/prev/src/dnd_macos.rs`).
- `src/platform/mod.rs`: the new modules.
- `src/platform_impl/macos/app_state.rs`: winit's default menu goes up
  only when the application has none, since iced starts prev, which puts
  up its menu bar, before winit's launch handler runs.
- `src/platform_impl/macos/view.rs`: the view answers `cut:`, `copy:`,
  `paste:` and `selectAll:` from the menu bar by handing the application
  the Command key press, the one that chose the item or, when it was
  chosen with the mouse, one made for it; without this, the menu's key
  equivalents would keep those keys from prev's text fields.
- `src/platform_impl/macos/window_delegate.rs` and `view.rs`: a new
  cursor is also set straight away when the pointer is over the view.
  winit sets it through cursor rects alone, which AppKit applies only
  when the mouse moves and not while a button is held, so a cursor prev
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
  prev uses no hand cursors, and iced's own widgets, such as buttons,
  checkboxes, menus and sliders, ask for them; this one place catches
  them all, on every system.

The full diff is `winit.patch` (`diff -ruN` of `src/` and `Cargo.toml`
against the crates.io release).

**Updating:** when iced moves to a newer winit, re-apply the patch to that
version, or drop the copy if winit comes to expose both.
