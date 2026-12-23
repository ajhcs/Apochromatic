//! SVG documents, parsed once and rendered at whatever scale the view needs.
//! Scripts and animation are not supported.

use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::decode::{DecodeError, Frame};

/// Renders are capped at this many pixels; larger zooms are scaled up.
const MAX_RENDER_PIXELS: f64 = 64.0 * 1024.0 * 1024.0;

// Bound the source before parsing, then the expanded graph before layout.
const MAX_MERMAID_BYTES: usize = 64 * 1024;
const MAX_MERMAID_NODES: usize = 256;

/// Fonts listed once, until they are let go.
type Fonts = Mutex<Option<Arc<usvg::fontdb::Database>>>;

static SYSTEM_FONTS: Fonts = Mutex::new(None);
static DIAGRAM_FONTS: Fonts = Mutex::new(None);

fn listed(
    fonts: &Fonts,
    list: impl FnOnce(&mut usvg::fontdb::Database),
) -> Arc<usvg::fontdb::Database> {
    let mut fonts = fonts.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(fonts.get_or_insert_with(|| {
        let mut database = usvg::fontdb::Database::new();
        list(&mut database);
        Arc::new(database)
    }))
}

/// Lets go of the lists of fonts. Documents still open keep theirs, and the
/// next one lists them again.
pub fn release_fonts() {
    for fonts in [&SYSTEM_FONTS, &DIAGRAM_FONTS] {
        let _ = fonts.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

/// System fonts, for text in SVGs.
fn fonts() -> Arc<usvg::fontdb::Database> {
    listed(&SYSTEM_FONTS, usvg::fontdb::Database::load_system_fonts)
}

/// Plain diagrams can use the same bundled fonts as the toolbar. This avoids
/// scanning the system font directories in both the layout and SVG libraries.
fn diagram_fonts() -> Arc<usvg::fontdb::Database> {
    listed(&DIAGRAM_FONTS, |database| {
        database.load_font_data(
            include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlex.ttf").to_vec(),
        );
        database.load_font_data(
            include_bytes!("../../../vendor/scramble-ui/assets/fonts/RobotoFlexBold.ttf").to_vec(),
        );
        database.set_sans_serif_family("Roboto Flex");
    })
}

#[derive(Clone)]
pub struct Svg {
    tree: Arc<usvg::Tree>,
}

impl std::fmt::Debug for Svg {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (width, height) = self.size();
        write!(formatter, "Svg({width}x{height})")
    }
}

impl Svg {
    /// Parses SVG or gzipped SVGZ. `resources` resolves relative image links.
    pub fn parse(bytes: &[u8], resources: Option<&Path>) -> Result<Self, DecodeError> {
        let options = usvg::Options {
            resources_dir: resources.map(Path::to_path_buf),
            fontdb: fonts(),
            ..usvg::Options::default()
        };
        Self::parse_with_options(bytes, &options)
    }

    fn parse_with_options(bytes: &[u8], options: &usvg::Options<'_>) -> Result<Self, DecodeError> {
        let tree = usvg::Tree::from_data(bytes, options)
            .map_err(|error| DecodeError::Invalid(error.to_string()))?;
        Ok(Self {
            tree: Arc::new(tree),
        })
    }

    pub fn parse_file(path: &Path) -> Result<Self, DecodeError> {
        let bytes = std::fs::read(path).map_err(|error| DecodeError::Io(error.to_string()))?;
        Self::parse(&bytes, path.parent())
    }

    /// Lay out a standalone Mermaid diagram once. Zoom, printing and export
    /// all reuse the same vector tree as the initial preview.
    pub fn parse_mermaid_file(path: &Path) -> Result<Self, DecodeError> {
        let io = |error: std::io::Error| DecodeError::Io(error.to_string());
        let mut source = Vec::new();
        std::fs::File::open(path)
            .map_err(io)?
            .take((MAX_MERMAID_BYTES + 1) as u64)
            .read_to_end(&mut source)
            .map_err(io)?;
        Self::parse_mermaid(&source)
    }

    fn parse_mermaid(source: &[u8]) -> Result<Self, DecodeError> {
        use mermaid_rs_renderer::{
            RenderOptions, compute_layout, parse_mermaid_strict, render_svg,
        };

        let too_large = || DecodeError::Invalid("Mermaid diagram exceeds preview limits".into());
        if source.len() > MAX_MERMAID_BYTES {
            return Err(too_large());
        }
        let input = std::str::from_utf8(source)
            .map_err(|_| DecodeError::Invalid("Mermaid diagrams must use UTF-8".into()))?
            .trim_start_matches('\u{feff}');
        // A & B --> C & D expands into four edges during parsing, before the
        // graph limits below can run. Bound that expansion for compact inputs.
        if input.lines().count() > 1024
            || input.lines().any(|line| line.len() > 4096)
            || input.matches('&').count() > 128
        {
            return Err(too_large());
        }
        let graph = parse_mermaid_strict(input)
            .map_err(|error| DecodeError::Invalid(format!("Mermaid: {error}")))?
            .graph;
        // Block diagrams allocate arrays from the specified number of columns,
        // even if the file contains only a single node.
        if graph.nodes.len() > MAX_MERMAID_NODES
            || graph.edges.len() > 512
            || graph.subgraphs.len() > 64
            || graph.block.as_ref().is_some_and(|block| {
                block.columns.unwrap_or(0) > MAX_MERMAID_NODES
                    || block.nodes.iter().any(|node| node.span > MAX_MERMAID_NODES)
            })
        {
            return Err(too_large());
        }
        // Keep the viewer's layout defaults independent of init directives.
        let mut options = RenderOptions::default();
        if input.is_ascii() {
            options.layout.fast_text_metrics = true;
            options.theme.font_family = "Roboto Flex, sans-serif".into();
        }
        let layout = compute_layout(&graph, &options.theme, &options.layout);
        let svg = render_svg(&layout, &options.theme, &options.layout);
        if svg.len() > 4 * 1024 * 1024 {
            return Err(too_large());
        }
        Self::parse_diagram_svg(svg.as_bytes())
    }

    fn parse_diagram_svg(bytes: &[u8]) -> Result<Self, DecodeError> {
        // Setting only resources_dir to None still lets usvg open absolute paths.
        let options = usvg::Options {
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _| None),
                resolve_string: Box::new(|_, _| None),
            },
            fontdb: if bytes.is_ascii() {
                diagram_fonts()
            } else {
                fonts()
            },
            font_family: "Roboto Flex".into(),
            ..usvg::Options::default()
        };
        Self::parse_with_options(bytes, &options)
    }

    /// Intrinsic size in CSS pixels.
    pub fn size(&self) -> (f32, f32) {
        let size = self.tree.size();
        (size.width(), size.height())
    }

    /// The scale actually used for `scale`, after the size cap.
    pub fn effective_scale(&self, scale: f32) -> f32 {
        let (width, height) = self.size();
        let pixels = f64::from(width * scale) * f64::from(height * scale);
        if pixels > MAX_RENDER_PIXELS {
            scale * (MAX_RENDER_PIXELS / pixels).sqrt() as f32
        } else {
            scale
        }
    }

    /// Renders the whole drawing at `scale` pixels per CSS pixel.
    pub fn render(&self, scale: f32) -> Result<Frame, DecodeError> {
        let scale = self.effective_scale(scale);
        let (width, height) = self.size();
        let pixel_width = (width * scale).ceil().max(1.0) as u32;
        let pixel_height = (height * scale).ceil().max(1.0) as u32;
        let mut pixmap = tiny_skia::Pixmap::new(pixel_width, pixel_height)
            .ok_or_else(|| DecodeError::Invalid("drawing is too large".into()))?;
        resvg::render(
            &self.tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        // Reuse the render buffer. Only translucent pixels need conversion
        // from tiny-skia's premultiplied colors to the viewer's straight RGBA.
        let mut pixels = pixmap.take();
        for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
            if *a != 0 && *a != 255 {
                let alpha = f64::from(*a) / 255.0;
                for channel in [r, g, b] {
                    *channel = (f64::from(*channel) / alpha + 0.5) as u8;
                }
            }
        }
        Ok(Frame {
            width: pixel_width,
            height: pixel_height,
            pixels,
            delay: Duration::ZERO,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_let_go_are_freed_once_no_document_has_them() {
        let list = Fonts::new(None);
        let held = listed(&list, |_| {});
        assert!(Arc::ptr_eq(&held, &listed(&list, |_| {})));
        let freed = Arc::downgrade(&held);
        drop(held);
        assert!(freed.upgrade().is_some());
        let _ = list.lock().unwrap().take();
        assert!(freed.upgrade().is_none());
    }

    const DRAWING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
        <rect x="0" y="0" width="20" height="20" fill="#ff0000"/>
        <circle cx="30" cy="10" r="5" fill="#0000ff" fill-opacity="0.5"/>
    </svg>"##;

    fn pixel(frame: &Frame, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * frame.width + x) * 4) as usize;
        frame.pixels[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn translucent_edges_match_tiny_skia() {
        let svg = Svg::parse(DRAWING, None).unwrap();
        let actual = svg.render(1.0).unwrap();
        let mut reference = tiny_skia::Pixmap::new(40, 20).unwrap();
        resvg::render(
            &svg.tree,
            tiny_skia::Transform::identity(),
            &mut reference.as_mut(),
        );
        let mut edges = 0;
        for (rgba, premultiplied) in actual
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .zip(reference.pixels())
        {
            let color = premultiplied.demultiply();
            if (1..125).contains(&color.alpha()) {
                edges += 1;
            }
            assert_eq!(
                rgba,
                [color.red(), color.green(), color.blue(), color.alpha()]
            );
        }
        assert!(edges > 0);
    }

    #[test]
    fn mermaid_labels_have_glyphs_and_scale() {
        fn has_label(group: &usvg::Group, label: &str) -> bool {
            group.children().iter().any(|node| match node {
                usvg::Node::Group(g) => has_label(g, label),
                usvg::Node::Text(t) => {
                    !t.flattened().children().is_empty()
                        && t.chunks().iter().any(|chunk| chunk.text().contains(label))
                }
                _ => false,
            })
        }
        let svg = Svg::parse_mermaid(b"\xef\xbb\xbfflowchart LR\n A[Input] --> B[Output]").unwrap();
        for word in ["Input", "Output"] {
            assert!(has_label(svg.tree.root(), word), "{word}");
        }
        let preview = svg.render(1.0).unwrap();
        assert!(preview.pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        assert!(svg.render(2.0).unwrap().width > preview.width);
    }

    #[test]
    fn mermaid_rejects_bad_or_oversized_diagrams() {
        assert!(Svg::parse_mermaid(b"not a diagram").is_err());
        assert!(Svg::parse_mermaid(b"flowchart LR\n subgraph X\n A --> B").is_err());
        assert!(Svg::parse_mermaid(&vec![b'a'; MAX_MERMAID_BYTES + 1]).is_err());
        assert!(Svg::parse_mermaid(b"block-beta\n columns 10000\n A").is_err());
    }

    #[test]
    fn diagram_images_are_inert() {
        let svg = Svg::parse_diagram_svg(br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">
          <image width="4" height="4" href="data:image/svg+xml,%3Csvg%20xmlns='http://www.w3.org/2000/svg'%20width='4'%20height='4'%3E%3Crect%20width='4'%20height='4'/%3E%3C/svg%3E"/>
        </svg>"#).unwrap();
        assert!(svg.render(1.0).unwrap().pixels.iter().all(|&v| v == 0));
    }

    #[test]
    fn renders_at_any_scale() {
        let svg = Svg::parse(DRAWING, None).unwrap();
        assert_eq!(svg.size(), (40.0, 20.0));
        let small = svg.render(1.0).unwrap();
        assert_eq!((small.width, small.height), (40, 20));
        assert_eq!(pixel(&small, 5, 5), [255, 0, 0, 255]);
        let large = svg.render(4.0).unwrap();
        assert_eq!((large.width, large.height), (160, 80));
        assert_eq!(
            pixel(&large, 120, 40)[2],
            255,
            "half transparent blue is not premultiplied"
        );
        assert!((120..=135).contains(&pixel(&large, 120, 40)[3]));
        assert_eq!(
            pixel(&large, 150, 5)[3],
            0,
            "outside the shapes is transparent"
        );
    }

    #[test]
    fn huge_scales_are_capped() {
        let svg = Svg::parse(DRAWING, None).unwrap();
        let scale = svg.effective_scale(10_000.0);
        assert!(scale < 10_000.0);
        let pixels = f64::from(40.0 * scale) * f64::from(20.0 * scale);
        assert!(pixels <= MAX_RENDER_PIXELS * 1.001);
    }

    #[test]
    fn reads_svgz_and_rejects_garbage() {
        use std::io::Write;
        let mut gzip = Vec::new();
        {
            let mut encoder = flate2::write::GzEncoder::new(&mut gzip, flate2::Compression::fast());
            encoder.write_all(DRAWING).unwrap();
        }
        assert_eq!(Svg::parse(&gzip, None).unwrap().size(), (40.0, 20.0));
        assert!(Svg::parse(b"<html>not svg</html>", None).is_err());
    }
}
