# Origin internal builds

These unsigned development archives are for Windows x64 and Ubuntu x64. macOS is untested and has no package. The file name and BUILD.txt identify the Git revision. Verify the adjacent SHA-256 file before extracting into a new folder. On Linux use `sha256sum -c *.sha256`. On Windows compare `Get-FileHash .\Origin-*.zip` with the checksum file.

## Running the app

- **Windows x64** — extract the ZIP and run `Origin.exe`. The CLI is `origin-cli.exe`.
- **Ubuntu 24.04 x64** — install `ffmpeg`, `libmpv2`, `libxkbcommon0` and a desktop session with a file portal. Extract with `tar -xzf` and run `./Origin`. The CLI is `./origin`. The launcher uses a local `libonnxruntime.so` when included. For the CLI set `ORT_DYLIB_PATH` to its absolute path.
- Use an empty test catalog by setting `ORIGIN_DESKTOP_DB` to an absolute path in a writable folder. The app can read and write the normal user catalog if this variable is omitted.

**Core** archives contain only Origin programs, the launcher on Linux, build metadata and this guide. No AI models, databases, user files or third-party runtime packages are uploaded. Install FFmpeg with ffprobe on PATH and libmpv ABI 2 for playback (on Windows place `libmpv-2.dll` beside Origin.exe). For AI search, configure ONNX Runtime with API 23 support and the corresponding model directories. The repository's docs/VISION.md, docs/SOUND.md and docs/DESKTOP.md cover model setup. The core build alone supports catalog and filename checks.

**Private** archives include local SigLIP 2, CLAP and multilingual models with ONNX Runtime. Windows includes FFmpeg, ffprobe and libmpv and can include whisper.cpp. Linux uses the system media libraries. OCR and speech require their respective workers. Keep private archives local pending distribution and license review.

## Building from the repository root

Use a native x64 Rust toolchain, a C compiler and Python 3.11 or later. Build the standard binaries without the screenshot-only ui-smoke feature.

```sh
cargo build --release --locked -p origin-cli -p origin-desktop
python scripts/package-dev.py --out target/archives
```

For local testing only, add `--private-pack PATH`. The pack directory must contain the siglip2, clap and multilingual directories, ORT-LICENSE and ORT-ThirdPartyNotices.txt. On Windows use the existing desktop pack described in docs/DESKTOP.md. On Ubuntu include the actual ONNX Runtime shared object as libonnxruntime.so. Packaging selects known files individually and refuses to replace an archive. Never publish the private pack or upload a folder containing test catalogs.
