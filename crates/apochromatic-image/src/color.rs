//! Color profiles. Every picture is brought to sRGB when it is read, and
//! the rest of the app knows only sRGB. A saved copy therefore never gets
//! the profile of the file it came from, unless that is sRGB as well.

use std::sync::Arc;

use moxcms::{
    ColorProfile, DataColorSpace, Layout, RenderingIntent, Transform8BitExecutor, TransformOptions,
};
use rayon::prelude::*;

use crate::threads;

/// Pixels converted at a time.
const BLOCK: usize = 1 << 14;

/// What a profile asks for.
enum Profile {
    /// sRGB, or so close that no color moves by more than a level.
    Srgb,
    Rgb(Arc<Transform8BitExecutor>),
    /// The gray levels in sRGB.
    Gray(Box<[u8; 256]>),
    Cmyk(Arc<Transform8BitExecutor>),
    /// Damaged, or of a kind that does not describe a picture's colors.
    Unknown,
}

impl Profile {
    fn read(bytes: &[u8]) -> Self {
        Self::try_read(bytes).unwrap_or(Self::Unknown)
    }

    fn try_read(bytes: &[u8]) -> Option<Self> {
        let profile = ColorProfile::new_from_slice(bytes).ok()?;
        let srgb = ColorProfile::new_srgb();
        let to_srgb = |from, to| {
            // The intent the profile was made for, as browsers do.
            let options = TransformOptions {
                rendering_intent: match profile.rendering_intent {
                    RenderingIntent::AbsoluteColorimetric => RenderingIntent::RelativeColorimetric,
                    intent => intent,
                },
                ..TransformOptions::default()
            };
            profile.create_transform_8bit(from, &srgb, to, options).ok()
        };
        match profile.color_space {
            DataColorSpace::Rgb => {
                let transform = to_srgb(Layout::Rgba, Layout::Rgba)?;
                Some(if keeps_colors(&*transform)? {
                    Self::Srgb
                } else {
                    Self::Rgb(transform)
                })
            }
            DataColorSpace::Gray => {
                let levels: [u8; 256] = std::array::from_fn(|level| level as u8);
                let mut rgb = [0; 256 * 3];
                to_srgb(Layout::Gray, Layout::Rgb)?
                    .transform(&levels, &mut rgb)
                    .ok()?;
                Some(Self::Gray(Box::new(std::array::from_fn(|at| rgb[at * 3]))))
            }
            DataColorSpace::Cmyk => Some(Self::Cmyk(to_srgb(Layout::Rgba, Layout::Rgba)?)),
            _ => None,
        }
    }
}

/// Whether a transform leaves colors all over the cube where they are.
fn keeps_colors(transform: &Transform8BitExecutor) -> Option<bool> {
    let step = |index: usize| (index * 17) as u8;
    let colors: Vec<u8> = (0..16 * 16 * 16)
        .flat_map(|index| {
            [
                step(index % 16),
                step(index / 16 % 16),
                step(index / 256),
                255,
            ]
        })
        .collect();
    let mut out = vec![0; colors.len()];
    transform.transform(&colors, &mut out).ok()?;
    Some(
        colors
            .iter()
            .zip(&out)
            .all(|(before, after)| before.abs_diff(*after) <= 1),
    )
}

/// Runs `transform` over four byte pixels in place. A transform fails only
/// for mismatched lengths, so none is left half done.
fn apply(transform: &Transform8BitExecutor, pixels: &mut [u8]) {
    let one = |before: &mut Vec<u8>, block: &mut [u8]| {
        before.clear();
        before.extend_from_slice(block);
        let _ = transform.transform(before, block);
    };
    let blocks = pixels.par_chunks_mut(BLOCK * 4);
    threads::run(|| blocks.for_each_init(Vec::new, one));
}

/// Brings RGBA pixels described by `profile` to sRGB. `gray` tells whether
/// the file stores a single channel, as a gray profile must be for.
pub(crate) fn to_srgb(rgba: &mut [u8], profile: &[u8], gray: bool) {
    match Profile::read(profile) {
        Profile::Rgb(transform) if !gray => apply(&*transform, rgba),
        Profile::Gray(levels) if gray => {
            let one = |block: &mut [u8]| {
                for pixel in block.as_chunks_mut::<4>().0 {
                    let level = levels[usize::from(pixel[0])];
                    *pixel = [level, level, level, pixel[3]];
                }
            };
            threads::run(|| rgba.par_chunks_mut(BLOCK * 4).for_each(one));
        }
        _ => {}
    }
}

/// Turns CMYK pixels, 255 for full ink, into sRGB with full opacity.
/// Returns whether `profile` describes such pixels.
pub(crate) fn cmyk_to_srgb(pixels: &mut [u8], profile: &[u8]) -> bool {
    let Profile::Cmyk(transform) = Profile::read(profile) else {
        return false;
    };
    apply(&*transform, pixels);
    true
}

/// Whether the four letters in its header say a profile is for CMYK.
pub(crate) fn is_cmyk(profile: &[u8]) -> bool {
    profile.get(16..20) == Some(b"CMYK")
}

/// Whether `profile` no longer describes the pixels that were read with it:
/// they are sRGB by now, and have three colors whatever the file had.
pub(crate) fn is_spent(profile: &[u8]) -> bool {
    !matches!(Profile::read(profile), Profile::Srgb | Profile::Unknown)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn display_p3() -> Vec<u8> {
        ColorProfile::new_display_p3().encode().unwrap()
    }

    pub(crate) fn srgb() -> Vec<u8> {
        ColorProfile::new_srgb().encode().unwrap()
    }

    #[test]
    fn srgb_changes_nothing_and_stays() {
        let before = [200, 40, 90, 17, 0, 255, 3, 255];
        let mut pixels = before;
        to_srgb(&mut pixels, &srgb(), false);
        assert_eq!(pixels, before);
        assert!(!is_spent(&srgb()));
    }

    #[test]
    fn wide_colors_move_and_spend_their_profile() {
        // Display P3 (200, 100, 50) is sRGB (215, 93, 31); alpha stays.
        let mut pixels = [200, 100, 50, 17];
        to_srgb(&mut pixels, &display_p3(), false);
        for (value, expected) in pixels.iter().zip([215u8, 93, 31, 17]) {
            assert!(value.abs_diff(expected) <= 2, "{pixels:?}");
        }
        assert!(is_spent(&display_p3()));
        // An RGB profile says nothing about a gray picture.
        let mut gray = [90, 90, 90, 255];
        to_srgb(&mut gray, &display_p3(), true);
        assert_eq!(gray, [90, 90, 90, 255]);
    }

    #[test]
    fn gray_levels_follow_their_gamma() {
        let linear = ColorProfile::new_gray_with_gamma(1.0).encode().unwrap();
        let mut pixels = [55, 55, 55, 200];
        to_srgb(&mut pixels, &linear, true);
        // Linear 55 of 255 is sRGB 128.
        assert!(pixels[0].abs_diff(128) <= 2, "{pixels:?}");
        assert_eq!(pixels[3], 200);
        assert!(
            is_spent(&linear),
            "a gray profile cannot go into an RGB file"
        );
    }

    #[test]
    fn junk_is_ignored() {
        let mut pixels = [1, 2, 3, 4];
        for junk in [&b""[..], b"fake icc profile", &srgb()[..200]] {
            to_srgb(&mut pixels, junk, false);
            assert!(!cmyk_to_srgb(&mut pixels, junk));
        }
        assert_eq!(pixels, [1, 2, 3, 4]);
    }
}
