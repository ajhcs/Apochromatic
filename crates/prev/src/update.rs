//! prev's updates from its GitHub releases, through scramble-ui's updater.

use scramble_ui::update::{App, Install, Kind, MacFormat, Updater};

/// The public half of prev's update key, which signs each release's manifest.
const KEY: &str = "b3efea1158133cc97059fd4539f1e2acc9d53114419d1b2113392ea59e4d7923";

/// The installs prev updates itself; Homebrew, Arch and Flatpak installs get a notice.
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

/// prev's Arch package builds from its release's PKGBUILD, as the AUR has none.
const ARCH: &str = "mkdir -p prev-update && cd prev-update && curl -fLO 'https://github.com/ajhcs/Apochromatic/releases/latest/download/{PKGBUILD,prev.install}' && makepkg -si";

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
