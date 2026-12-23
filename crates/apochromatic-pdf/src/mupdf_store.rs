//! What MuPDF keeps to draw pages again faster: decoded pictures and fonts,
//! up to 256 MB of them for as long as a document is open.

#![allow(unsafe_code)]

use mupdf::Context;

/// How much may stay, in percent of the 256 MB. That holds the fonts and
/// small pictures of any page, but no photos.
const KEPT: std::ffi::c_uint = 5;

// `Context` is a pointer to MuPDF's own and nothing else. The version of the
// crate is fixed in `Cargo.toml`, since the field is not public.
const _: () = assert!(size_of::<Context>() == size_of::<*mut mupdf_sys::fz_context>());

/// Lets go of most of it, for when nothing is being drawn. What a page or a
/// drawing still uses stays.
pub fn shrink() {
    let context = Context::get();
    // SAFETY: the size says that the pointer is all there is, and it is this
    // thread's context, alive until the thread ends. MuPDF takes its own lock.
    unsafe {
        let context = std::ptr::from_ref(&context).cast::<*mut mupdf_sys::fz_context>();
        mupdf_sys::fz_shrink_store(context.read(), KEPT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_context_is_a_pointer_to_mupdfs_own() {
        let mut context = Context::get();
        let before = context.aa_level();
        for level in [0, 4] {
            context.set_aa_level(level);
            // SAFETY: as in `shrink`.
            let read = unsafe {
                let raw = std::ptr::from_ref(&context).cast::<*mut mupdf_sys::fz_context>();
                mupdf_sys::fz_aa_level(raw.read())
            };
            assert_eq!(read, level);
        }
        context.set_aa_level(before);
        shrink();
        assert_eq!(context.aa_level(), before);
    }
}
