# Packaging Apochromatic

Apochromatic uses its own app ID, installer upgrade code and GitHub repository. The application opens the fork's releases in a browser. It has no in-app installer or update signing key.

The build recipes below come from `prev`, by Scramble Tools. The previous publisher's code signing and notarization accounts, domains and distribution channels do not apply to this fork. Configure your own before using the signing workflow. For local Windows builds, follow the README and the Windows CI packaging steps.

| Path | What |
|---|---|
| `data/io.github.ajhcs.Apochromatic.desktop` | Desktop entry |
| `data/io.github.ajhcs.Apochromatic.metainfo.xml` | AppStream metadata |
| `data/icons/hicolor/` | App icon: the SVG and PNGs made from it |
| `docs/Apochromatic.1` | Man page |
| `docs/THIRD-PARTY.md` | Bundled components and their licenses, from `scripts/third-party.py` |
| `docs/THIRD-PARTY-LICENSES.txt` | Their copyright notices and license texts, from the same script |
| `docs/CREDITS.md`, `site/crates.html` | The credits: edit `site/credits.html`, then run the same script |
| `scripts/dist-install.sh` | Installs a build and the files above into a system layout; every package uses it |
| `packaging/arch/` | AUR packages `apochromatic` (release tarball) and `apochromatic-git` |
| `packaging/nfpm.yaml` | Debian and RPM packages, made with nfpm |
| `packaging/appimage/build.sh` | The AppImage |
| `packaging/flatpak/` | Flatpak manifest and the crate sources it builds from |
| `packaging/windows/` | Windows MSI (WiX 5) and zip, made by `build.ps1`; `check-dlls.py`, which copies in the Visual C++ runtime Apochromatic.exe and heif.dll load and fails if they load any other DLL that neither ships nor comes with Windows; `install-test.ps1`; the ARM64 patch for mupdf-sys; `msvc-toolset.ps1`, which builds MuPDF with the installed Visual Studio's toolset; `bindgen-headers.ps1`, which has MuPDF's bindings read clang's own headers; `vcpkg/`, the pinned, decode-only `heif.dll` (move its baseline to update libheif, libde265 and aom) |
| `packaging/macos/bundle.sh` | Apochromatic.app and its disk image, with an Info.plist for the file types it opens, for Apple Silicon or, with `--arch x86_64`, Intel Macs |
| `packaging/macos/build-libheif.sh` | The decode-only libheif Apochromatic.app carries, from pinned, checksummed sources, for either kind of Mac (the Intel one needs nasm); update its versions and checksums for new libheif, libde265 and aom releases |
| `scripts/cross-setup.sh` | Prepares Ubuntu to cross-compile for RISC-V |
| `.github/workflows/release.yml` | Builds all of them but the macOS ones for a tag and drafts the GitHub release |
| `.github/workflows/install-test.yml`, `scripts/install-test.sh` | Installs each package on a clean system and starts Apochromatic: the MSI and zip in a Windows Server container without the Visual C++ Redistributable, the .deb, .rpm, AppImage, tarball and Flatpak in containers of the distributions they are for (RISC-V emulated), the disk images on macOS, the Intel one under Rosetta, checking that they link nothing outside the app and the system |

Each package is built for x86_64 and ARM64 on GitHub's runners of that
architecture; the Linux .deb, .rpm and tarball are also cross-compiled
for RISC-V, which has no runners.

Releases have no macOS packages for now, as GitHub's Macs are often not
to be had. Run the release workflow by hand to build them. Both disk
images are built on Apple Silicon: `Apochromatic-X.Y.Z-arm64.dmg`, and
`Apochromatic-X.Y.Z-x86_64.dmg` for Intel Macs, cross-compiled and
started under Rosetta.

Packages are built with `APOCHROMATIC_PRODUCTION=1`, which makes the installed
copy: settings in `Apochromatic.toml` (`~/.config` on Linux, `%APPDATA%\Apochromatic` on
Windows, `~/Library/Application Support/Apochromatic` on macOS), data under
`Apochromatic`, app id `io.github.ajhcs.Apochromatic`.
Builds without it are development builds.
