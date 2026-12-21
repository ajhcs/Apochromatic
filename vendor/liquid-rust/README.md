# Liquid Rust for Apochromatic

Vendored from [al1h3n/liquid-rust at e5558ce](https://github.com/al1h3n/liquid-rust/tree/e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4)
under the original MIT or Apache-2.0 terms in this directory.

This copy contains the 0.2.6 library and shaders. The demo applications and
their dependencies are omitted. To share iced 0.14's device and render passes,
the manifest targets wgpu 27, glam 0.25 and Rust 1.95. The render descriptors
in `src/renderer.rs` use wgpu 27's multiview fields. The application owns
backdrop layout, image decoding, color treatment and frame caching.
