//! Apochromatic's shared glass. The broad face of a control is an iced
//! gradient. A small, cached RGBA image supplies the curved edge, so the
//! same optics work with both the GPU and software renderers. It contains
//! only lighting, never pixels from the user's document.
//!
//! The distance, bevel, refraction and directional light calculations below
//! are adapted from al1h3n/liquid-rust, src/shaders/glass.wgsl, revision
//! e5558cea5c52d5c73ab4a3e01056868ab4a0d1f4 (MIT, ../LICENSE-liquid-rust).

use std::{cell::RefCell, collections::VecDeque, f32::consts::PI};

use iced::advanced::image::{Handle, Image, Renderer as _};
use iced::widget::container;
use iced::{Background, Border, Color, Element, Rectangle, Shadow, Theme, Vector, gradient};

use crate::{Scheme, blend, faded, shape};

/// A raised translucent surface. The child supplies padding and dimensions.
pub fn panel<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content)
        .style(|theme: &Theme| surface(&Scheme::of(theme), shape::surface(), 0.86))
        .into()
}

/// A little color in the shadow keeps the glass clear over light paper.
pub(crate) fn depth(s: &Scheme, lift: f32) -> Shadow {
    Shadow {
        color: faded(
            blend(s.shadow, s.primary, if s.dark { 0.04 } else { 0.42 }),
            if s.dark { 0.32 } else { 0.16 },
        ),
        offset: Vector::new(0.0, lift),
        blur_radius: 2.0 + 3.25 * lift,
    }
}

pub(crate) fn rim(s: &Scheme, radius: f32) -> Border {
    Border {
        radius: radius.into(),
        color: faded(Color::WHITE, if s.dark { 0.18 } else { 0.86 }),
        width: 1.0,
    }
}

/// Tint follows the current accent (including grayscale themes). The top
/// specular line is narrow to leave text over a steady, high-contrast face.
pub(crate) fn chrome(s: &Scheme, opacity: f32) -> Background {
    let face = s.chrome;
    let crest = blend(face, Color::WHITE, if s.dark { 0.13 } else { 0.82 });
    gradient::Linear::new(PI)
        .add_stop(0.0, crest)
        .add_stop(
            0.036,
            blend(face, Color::WHITE, if s.dark { 0.026 } else { 0.38 }),
        )
        .add_stop(0.55, face)
        .add_stop(0.976, blend(face, s.primary, 0.035))
        .add_stop(1.0, blend(face, s.primary, 0.09))
        .scale_alpha(opacity)
        .into()
}

pub(crate) fn surface(s: &Scheme, radius: f32, opacity: f32) -> container::Style {
    let mut shadow = depth(s, 5.0);
    shadow.color.a *= opacity;
    let mut border = rim(s, radius);
    border.color.a *= opacity;
    container::Style {
        background: Some(chrome(s, opacity)),
        text_color: Some(s.on_surface),
        border,
        shadow,
        ..Default::default()
    }
}

/// Raised glass behind a related set of toolbar tools.
pub(crate) fn cluster(theme: &Theme) -> container::Style {
    let s = Scheme::of(theme);
    let body = if s.dark {
        s.surface_container_highest
    } else {
        Color::WHITE
    };
    container::Style {
        background: Some(face(body, false).scale_alpha(if s.dark { 0.7 } else { 0.6 })),
        border: rim(&s, shape::FULL),
        shadow: depth(&s, 1.0),
        text_color: Some(s.on_surface),
        ..Default::default()
    }
}

/// Recessed text wells have a hairline of shade at the top.
pub(crate) fn well(s: &Scheme) -> Background {
    let body = s.surface_container_lowest;
    gradient::Linear::new(PI)
        .add_stop(0.0, blend(body, s.on_surface, 0.11))
        .add_stop(0.15, blend(body, s.on_surface, 0.025))
        .add_stop(1.0, body)
        .scale_alpha(0.87)
        .into()
}

/// The convex face flattens and catches the light below when pressed.
pub(crate) fn face(color: Color, pressed: bool) -> Background {
    let opacity = color.a;
    let color = faded(color, 1.0);
    let light = |amount| blend(color, Color::WHITE, amount);
    let shade = |amount| blend(color, Color::BLACK, amount);
    gradient::Linear::new(if pressed { 0.0 } else { PI })
        .add_stop(0.0, light(0.33))
        .add_stop(0.12, light(0.095))
        .add_stop(0.48, color)
        .add_stop(0.9, shade(if pressed { 0.14 } else { 0.055 }))
        .add_stop(1.0, light(0.06))
        .scale_alpha(opacity)
        .into()
}

// The circular-corner case of liquid-rust's sdg_rrect. Return signed
// distance and the outward normal, including the straight sections.
fn sdg_rrect(x: f32, y: f32, half_w: f32, half_h: f32, r: f32) -> (f32, f32, f32) {
    let wx = x.abs() - (half_w - r);
    let wy = y.abs() - (half_h - r);
    if wx.max(wy) > 0.0 {
        let qx = wx.max(0.0);
        let qy = wy.max(0.0);
        let l = (qx * qx + qy * qy).sqrt();
        (l - r, x.signum() * qx / l, y.signum() * qy / l)
    } else if wx > wy {
        (wx - r, x.signum(), 0.0)
    } else {
        (wy - r, 0.0, y.signum())
    }
}

fn bevel_slope(t: f32) -> f32 {
    let u = 1.0 - t;
    let u3 = u * u * u;
    u3 * (1.0 - u3 * u).max(1e-5).powf(-0.75)
}

fn refract_offset(slope: f32, eta: f32) -> f32 {
    let theta = slope.atan();
    (theta - (theta.sin() / eta).clamp(-1.0, 1.0).asin()).tan()
}

// A fixed studio light above the left edge and a softer return light
// below. Use lateral ray travel through a four-point squircle bevel to
// spread the reflection over the edge without displacing any document text.
fn reflection(distance: f32, nx: f32, ny: f32) -> u8 {
    if !(-4.0..=0.0).contains(&distance) {
        return 0;
    }
    let facing = -0.6 * nx - 0.8 * ny;
    let splay = 0.19;
    let strength = if facing > 0.0 { 1.0 } else { 0.4 };
    let direction = splay + (strength - splay) * facing * facing;
    let line = (distance / (0.25 * (1.0 + splay))).exp();
    let travel = refract_offset(bevel_slope(-distance / 4.0), 1.5);
    (255.0 * (direction * (2.5 * line + 0.66 * travel)).min(1.0)) as u8
}

// Quantize to half a logical point. Bound the cache and bypass very large,
// continuously resizing surfaces (lists, panels) entirely.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Lens {
    width: u16,
    height: u16,
    radius: u16,
}

impl Lens {
    fn texture(self) -> Handle {
        let w = usize::from(self.width);
        let h = usize::from(self.height);
        let mut rgba = vec![255; w * h * 4];
        let half_w = w as f32 / 4.0;
        let half_h = h as f32 / 4.0;
        let r = (f32::from(self.radius) * 0.5).min(half_w).min(half_h);
        for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (i % w) as f32 * 0.5 + 0.25 - half_w;
            let y = (i / w) as f32 * 0.5 + 0.25 - half_h;
            let (d, nx, ny) = sdg_rrect(x, y, half_w, half_h, r);
            pixel[3] = reflection(d, nx, ny);
        }
        Handle::from_rgba(w as u32, h as u32, rgba)
    }

    fn cached(self) -> Handle {
        thread_local! {
            static CACHE: RefCell<VecDeque<(Lens, Handle)>> = const { RefCell::new(VecDeque::new()) };
        }
        CACHE.with_borrow_mut(|cache| {
            if let Some((_, image)) = cache.iter().find(|(key, _)| *key == self) {
                return image.clone();
            }
            if cache.len() >= 32 {
                cache.pop_front();
            }
            let image = self.texture();
            cache.push_back((self, image.clone()));
            image
        })
    }
}

pub(crate) fn draw_rim(
    renderer: &mut iced::Renderer,
    bounds: Rectangle,
    clip: Rectangle,
    radius: f32,
    opacity: f32,
) {
    if !(6.0..=300.0).contains(&bounds.width)
        || !(6.0..=64.0).contains(&bounds.height)
        || opacity <= 0.0
    {
        return;
    }
    let lens = Lens {
        width: (bounds.width * 2.0).round() as u16,
        height: (bounds.height * 2.0).round() as u16,
        radius: (radius * 2.0).round() as u16,
    };
    renderer.draw_image(
        Image::new(lens.cached()).opacity(opacity).snap(true),
        bounds,
        clip,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn illumination_is_confined_to_the_rounded_edge() {
        let sample = |x, y| {
            let (d, nx, ny) = sdg_rrect(x, y, 40.0, 20.0, 20.0);
            reflection(d, nx, ny)
        };
        assert_eq!(sample(0.0, 0.0), 0);
        assert_eq!(sample(39.5, 19.5), 0);
        assert!(sample(0.0, -19.75) > sample(0.0, 19.75));
        assert!(sample(0.0, 19.75) > 0);
        assert!(refract_offset(bevel_slope(0.0), 1.5).is_finite());
    }

    #[test]
    fn identical_controls_share_one_texture() {
        let lens = Lens {
            width: 80,
            height: 80,
            radius: 40,
        };
        assert_eq!(lens.cached().id(), lens.cached().id());
    }
}
