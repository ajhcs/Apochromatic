//! Apochromatic's updates from its GitHub releases, through scramble-ui's updater.

use scramble_ui::update::{App, Install, Kind, MacFormat, Updater};

/// The public half of the key that signs each release's manifest. It came with
/// `prev` and belongs to Scramble Tools; a release of ours needs its own.
const KEY: &str = "b3efea1158133cc97059fd4539f1e2acc9d53114419d1b2113392ea59e4d7923";

/// The installs Apochromatic updates itself; Homebrew, Arch and Flatpak installs get a notice.
const INSTALLS: &[Kind] = &[
    Kind::WindowsMsi,
    Kind::WindowsZip,
    Kind::MacDiskImage,
    Kind::AppImage,
    Kind::Tarball,
    Kind::Binary,
    Kind::Deb,
    Kind::Rpm,
];

/// Apochromatic's Arch package builds from its release's PKGBUILD, as the AUR has none.
const ARCH: &str = "mkdir -p apochromatic-update && cd apochromatic-update && curl -fLO 'https://github.com/ajhcs/Apochromatic/releases/latest/download/{PKGBUILD,apochromatic.install}' && makepkg -si";

pub const APP: App = App {
    name: "Apochromatic",
    repo: "ajhcs/Apochromatic",
    version: env!("CARGO_PKG_VERSION"),
    production: prev_store::paths::PRODUCTION,
    key: KEY,
    mac: MacFormat::DiskImage,
    installs: INSTALLS,
    arch: Some(ARCH),
};

/// The Updates row; the `example-update` feature shows the next release in it, for the website's pictures.
pub fn updater() -> Updater {
    if cfg!(feature = "example-update") {
        let (release, patch) = APP.version.rsplit_once('.').expect("a version");
        let patch: u32 = patch.parse().expect("a patch number");
        let appimage = Install::AppImage {
            file: "Apochromatic.AppImage".into(),
        };
        return Updater::example(APP, &format!("{release}.{}", patch + 1), appimage);
    }
    Updater::new(APP)
}
