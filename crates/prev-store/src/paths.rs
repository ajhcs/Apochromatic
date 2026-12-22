//! Where Apochromatic keeps its own files: the XDG base directories, on Windows
//! `%APPDATA%` and `%LOCALAPPDATA%`, and on macOS `~/Library`.

use std::env;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

/// Set when built by `scripts/install.sh`. Every other build is a
/// development build, which keeps its own settings, data and instance
/// socket so it never disturbs the installed copy.
pub const PRODUCTION: bool = option_env!("APOCHROMATIC_PRODUCTION").is_some();

const APP_DIR: &str = if PRODUCTION {
    "Apochromatic"
} else {
    "Apochromatic-dev"
};

/// The folder in `APOCHROMATIC_HIDDEN`, which turns a run into one that
/// shows nothing, to measure the app on a computer someone is using
/// (Windows only). Settings, data and caches go to that folder and the
/// instance pipe is named after it, so the run never meets the user's own.
/// The vendored winit reads the same variable and keeps every window
/// hidden; dialogs, printing and links to other apps do nothing.
pub fn hidden_run() -> Option<&'static Path> {
    static FOLDER: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOLDER
        .get_or_init(|| env::var_os(HIDDEN).map(PathBuf::from))
        .as_deref()
}

pub const HIDDEN: &str = "APOCHROMATIC_HIDDEN";

#[cfg(not(any(windows, target_os = "macos")))]
fn xdg_dir(variable: &str, fallback_under_home: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home().map(|home| home.join(fallback_under_home)))
}

/// A folder named by a Windows environment variable, such as `APPDATA`.
#[cfg(windows)]
fn known_dir(variable: &str) -> Option<PathBuf> {
    if let Some(folder) = hidden_run() {
        return Some(folder.to_path_buf());
    }
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// The home folder: `$HOME`, or `%USERPROFILE%` on Windows.
pub fn home() -> Option<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(variable).map(PathBuf::from)
}

/// `$XDG_CONFIG_HOME/Apochromatic`, where settings were kept before they moved
/// to `config_file`.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn config_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config").map(|dir| dir.join(APP_DIR))
}

/// `%APPDATA%\Apochromatic`, which also holds the settings file.
#[cfg(windows)]
pub fn config_dir() -> Option<PathBuf> {
    known_dir("APPDATA").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_CONFIG_HOME/Apochromatic.toml`, the settings file (`Apochromatic-dev.toml` for
/// development builds).
#[cfg(not(any(windows, target_os = "macos")))]
pub fn config_file() -> Option<PathBuf> {
    xdg_dir("XDG_CONFIG_HOME", ".config").map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// `%APPDATA%\Apochromatic\Apochromatic.toml` (`Apochromatic-dev` for development builds).
#[cfg(windows)]
pub fn config_file() -> Option<PathBuf> {
    config_dir().map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// Where Apochromatic keeps the user's data, as chosen in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    pub signatures: PathBuf,
    pub versions: PathBuf,
    pub bookmarks: PathBuf,
}

impl Locations {
    /// Under `$XDG_DATA_HOME/Apochromatic`: `signatures/`, `versions/` and
    /// `bookmarks.toml`.
    pub fn defaults() -> Option<Self> {
        let data = data_dir()?;
        Some(Self {
            signatures: data.join("signatures"),
            versions: data.join("versions"),
            bookmarks: data.join("bookmarks.toml"),
        })
    }
}

static LOCATIONS: RwLock<Option<Locations>> = RwLock::new(None);

/// Sets where the stores keep their files, from the settings.
pub fn set_locations(locations: Locations) {
    *LOCATIONS
        .write()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(locations);
}

/// The locations in use: those set from the settings, or the defaults.
pub fn locations() -> Option<Locations> {
    let set = LOCATIONS
        .read()
        .unwrap_or_else(|poison| poison.into_inner())
        .clone();
    set.or_else(Locations::defaults)
}

/// Replaces a leading `~` with the home folder.
pub fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), home()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_path_buf(),
    }
}

/// Writes paths under the home folder with `~`, for a readable file.
pub fn abbreviate_home(path: &Path) -> PathBuf {
    match home() {
        Some(home) if path.starts_with(&home) && home != Path::new("/") => {
            Path::new("~").join(path.strip_prefix(&home).unwrap_or(path))
        }
        _ => path.to_path_buf(),
    }
}

/// `$XDG_DATA_HOME/Apochromatic`, for version history and signatures.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn data_dir() -> Option<PathBuf> {
    xdg_dir("XDG_DATA_HOME", ".local/share").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_STATE_HOME/Apochromatic`, for recent files and window state.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn state_dir() -> Option<PathBuf> {
    xdg_dir("XDG_STATE_HOME", ".local/state").map(|dir| dir.join(APP_DIR))
}

/// `$XDG_CACHE_HOME/Apochromatic`, for files made for other apps, such as pages
/// dragged out as a PDF.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn cache_dir() -> Option<PathBuf> {
    xdg_dir("XDG_CACHE_HOME", ".cache").map(|dir| dir.join(APP_DIR))
}

/// `%APPDATA%\Apochromatic`, roaming with the user, for version history and
/// signatures.
#[cfg(windows)]
pub fn data_dir() -> Option<PathBuf> {
    config_dir()
}

/// `%LOCALAPPDATA%\Apochromatic`, kept on this computer.
#[cfg(windows)]
pub fn state_dir() -> Option<PathBuf> {
    known_dir("LOCALAPPDATA").map(|dir| dir.join(APP_DIR))
}

/// `%LOCALAPPDATA%\Apochromatic\cache`.
#[cfg(windows)]
pub fn cache_dir() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("cache"))
}

/// `$XDG_RUNTIME_DIR/Apochromatic`, for the single instance socket. macOS has
/// no runtime folder; there it is under `$TMPDIR`, which macOS gives each
/// user.
pub fn runtime_dir() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR")
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| env::var_os("TMPDIR"))
                .flatten()
        })
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map(|dir| dir.join(APP_DIR))
}

/// `~/Library/Application Support/Apochromatic`, which holds the settings file,
/// data and state, as Mac apps keep theirs.
#[cfg(target_os = "macos")]
fn application_support() -> Option<PathBuf> {
    home().map(|home| home.join("Library/Application Support").join(APP_DIR))
}

/// The folder the settings file sits in; on macOS it never moved.
#[cfg(target_os = "macos")]
pub fn config_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Application Support/Apochromatic/Apochromatic.toml`.
#[cfg(target_os = "macos")]
pub fn config_file() -> Option<PathBuf> {
    application_support().map(|dir| dir.join(format!("{APP_DIR}.toml")))
}

/// `~/Library/Application Support/Apochromatic`, for version history and
/// signatures.
#[cfg(target_os = "macos")]
pub fn data_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Application Support/Apochromatic`, for recent files and window
/// state.
#[cfg(target_os = "macos")]
pub fn state_dir() -> Option<PathBuf> {
    application_support()
}

/// `~/Library/Caches/Apochromatic`.
#[cfg(target_os = "macos")]
pub fn cache_dir() -> Option<PathBuf> {
    home().map(|home| home.join("Library/Caches").join(APP_DIR))
}

/// `path` made absolute with links resolved, as `std::fs::canonicalize`
/// does, but in the form people know: on Windows without the `\\?\`
/// prefix it adds. `path` itself when it cannot be resolved.
pub fn canonical(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    simplify(resolved)
}

#[cfg(windows)]
fn simplify(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else if let Some(local) = text.strip_prefix(r"\\?\") {
        PathBuf::from(local)
    } else {
        path
    }
}

#[cfg(not(windows))]
fn simplify(path: PathBuf) -> PathBuf {
    path
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn canonical_paths_drop_the_verbatim_prefix() {
        assert_eq!(
            simplify(PathBuf::from(r"\\?\UNC\server\share\a.pdf")),
            PathBuf::from(r"\\server\share\a.pdf")
        );
        assert_eq!(
            simplify(PathBuf::from(r"\\?\C:\Users\me\a.pdf")),
            PathBuf::from(r"C:\Users\me\a.pdf")
        );
        assert_eq!(
            simplify(PathBuf::from(r"C:\a.pdf")),
            PathBuf::from(r"C:\a.pdf")
        );
    }
}
