# Apochromatic on Windows x64

From PowerShell at the repository root, run the app with `.\scripts\windows-dev.ps1`. Close the previous development window before rebuilding.

| Command | Result |
| --- | --- |
| `.\scripts\windows-dev.ps1 Check` | Type-check the workspace |
| `.\scripts\windows-dev.ps1 Test` | Run the workspace tests |
| `.\scripts\windows-dev.ps1 Build` | Build and print the executable path |
| `.\scripts\windows-dev.ps1 Run -Release` | Run an optimized development build |

Both profiles use `%APPDATA%\Apochromatic-dev`. PDF and image edits can still save in place. Use copies of documents for testing.

## Setting up a fresh checkout

Install stable Rust for the x64 MSVC target, Visual Studio C++ Build Tools with the Windows SDK, and LLVM with Clang. If LLVM is outside its standard installation directory, set `LIBCLANG_PATH` to its `bin` folder. The script asks Clang for the headers required by MuPDF.

For a local toolchain, place `libclang.dll` in `.local\llvm\bin`. If you have the library without `clang.exe`, put the absolute path to Clang's resource include folder in `.local\clang-include.txt` on one line without quotes. That folder must contain Clang's `stddef.h`. Existing `LIBCLANG_PATH` and `BINDGEN_EXTRA_CLANG_ARGS` take precedence.

For HEIC and AVIF, put [heif.dll](../packaging/windows/vcpkg/README.md) in `.local\runtime`. The script copies it and any adjacent x64 Visual C++ runtime files named `msvcp140.dll`, `vcruntime140.dll` and `vcruntime140_1.dll` beside the executable. Keep `.local` out of Git.

## GPU previews

The ignored render test draws the app offscreen with wgpu, using a temporary profile. It covers the welcome view, compact and regular Settings, the PDF toolbar at 1× and 2×, a menu and an open note. The 4× lens samples check that changing one symbol affects its own edge, leaves the neighboring control alone and keeps the image center stable under pointer movement. It requires a working GPU adapter. Run it from the project directory with your Clang environment configured as above.

```powershell
$env:APOCHROMATIC_PREVIEWS = "$PWD\.local\previews"
cargo test --locked -p apochromatic --bin Apochromatic gpu_previews -- --ignored --nocapture
```

## Working on the fork

Check `git remote -v` before pushing. The fork is `origin` and the original prev repository is `upstream`. Start a change with `git switch -c my-change`, run the tests, review `git diff`, commit the intended files, then run `git push -u origin HEAD`.
