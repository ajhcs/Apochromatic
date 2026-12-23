# Build Apochromatic

Use Rust 1.95 or newer. Run commands from the repository root. Cargo builds MuPDF from source, so the first build takes longer.

## Windows

Follow the [Windows setup guide](WINDOWS-DEV.md) to install the MSVC toolchain, Windows SDK and LLVM. Start an optimized development build from PowerShell.

```powershell
.\scripts\windows-dev.ps1 Run -Release
```

For HEIC and AVIF, put [heif.dll](../packaging/windows/vcpkg/README.md) next to the executable or follow the Windows guide to copy it automatically. The [packaging script](../packaging/windows/build.ps1) builds the MSI and portable ZIP.

## Linux

Install the build dependencies for your distribution.

```sh
# Debian and Ubuntu
sudo apt install clang libclang-dev pkg-config libfontconfig1-dev libfreetype-dev libxkbcommon-dev libwayland-dev

# Arch
sudo pacman -S clang pkgconf fontconfig freetype2 libxkbcommon wayland
```

```sh
cargo run --locked --release -p apochromatic --bin Apochromatic
```

Optional packages include `libheif` for HEIC and AVIF, `wl-clipboard` for copying and pasting images on Wayland, and `curl` for browser drops that supply only an image URL.

To add the app to your launcher and Open With menu, run [scripts/install.sh](../scripts/install.sh). It installs under `~/.local`. Set `APOCHROMATIC_NO_HYPRLAND=1` to skip the Hyprland opacity rule.

## macOS

Install the Xcode Command Line Tools and run the app.

```sh
xcode-select --install
cargo run --locked --release -p apochromatic --bin Apochromatic
```

[Bundle the app](../packaging/macos/bundle.sh) with `packaging/macos/bundle.sh` or add `--dmg` for a disk image. For HEIC and AVIF, run [build-libheif.sh](../packaging/macos/build-libheif.sh) first with CMake and Ninja installed. The bundler can also use Homebrew’s libheif for local development.

## Check a change

```sh
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

See [GPU previews](WINDOWS-DEV.md#gpu-previews) for rendering checks and [preview benchmarks](PREVIEW-PERFORMANCE.md#repeat-the-check) for file performance.

Plain Cargo builds use separate development settings and data, even with `--release`. They can run alongside an installed copy. Both builds can write to files you edit. Test on copies. For production packaging with `APOCHROMATIC_PRODUCTION=1`, see [release instructions](RELEASING.md).
