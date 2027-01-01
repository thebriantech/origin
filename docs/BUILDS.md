# Origin desktop builds

These unsigned alpha archives are for Windows x64 and Ubuntu 24.04 x64. macOS is untested and has no package. The file name and BUILD.txt identify the Git revision. Verify the adjacent SHA-256 file before extracting into a new folder. On Linux use `sha256sum -c *.sha256`. On Windows compare `Get-FileHash .\Origin-*.zip` with the checksum file.

## AI setup in development builds

The published alpha.1 uses [manual setup](https://github.com/thebriantech/origin/blob/v0.1.0-alpha.1/docs/BUILDS.md). In newer desktop builds choose **AI models** in the sidebar or **Set up AI** in an empty library. Choose **Install 3 models** for the three search models or click the yellow **ⓘ** beside a feature to install only what it needs. No Python, terminal or administrator account is needed for the model installer on a system with curl and tar available.

| Feature | Approximate download | What it enables |
| --- | ---: | --- |
| Images & video | 394 MiB | Find a photo or shot by text or reference image |
| Sound effects | 593 MiB | Find indexed sounds by description or sample |
| Multilingual text | 133 MiB | Search existing OCR and speech text by meaning |

Origin downloads the selected files from Hugging Face and missing ONNX Runtime and media tools from GitHub. Allow up to 189 MiB extra for these downloads on Windows, 161 MiB on Ubuntu, and additional space for extraction. SHA-256 verification precedes installation. Cancel stops the current download and retains completed packs. Setup uses system curl and tar on Windows and Linux. On Ubuntu the two commands must be in /usr/bin.

Choose **Add folder** for a new library or **Refresh folders** to queue online sources again. Origin leaves originals and existing catalog entries in place. **Check & repair** reuses valid files and replaces damaged files. **Update** appears when a later build specifies a new model revision. **Remove** asks for confirmation and only removes packs managed by Origin. Shared tools and existing vectors remain. Manually installed packs beside the app or selected by environment variables take precedence and are verified in place.

The default download folder is `%LOCALAPPDATA%\Origin\packs` on Windows and `$XDG_DATA_HOME/Origin/packs` (normally `~/.local/share/Origin/packs`) on Linux. Use an absolute `ORIGIN_PACKS_DIR` to override it. Reserve this folder for Origin. The CLI requires explicit model and runtime paths. The three-model button excludes playback, OCR and transcription.

### Optional tools

- **Media processing** installs FFmpeg and ffprobe independently. You can import media and use **Find sound** without downloading any AI models.
- **Audio & video playback** downloads libmpv on Windows (about 32 MiB). Ubuntu uses the system package `libmpv2`.
- **On-screen text** uses Windows OCR when available. If no supported language is installed, **Language settings** opens Windows Settings. Install the OCR language data there, then reopen setup. Ubuntu offers Tesseract and English data. Install additional language data separately if needed.
- **Speech to text** downloads whisper.cpp and multilingual Whisper tiny (about 85 MiB), plus any missing media tools.
- On Ubuntu, **Install via Ubuntu** for playback or OCR requests system authorization through PolicyKit and runs APT. You can decline and continue browsing. Windows playback and Whisper use the user download folder. See [component sources](../THIRD_PARTY.md).
- For OCR and speech, choose **Enable for imports** and **Refresh folders** to include existing files. Files are only processed locally.

## Running the app

- **Windows x64** — extract the ZIP and run `Origin.exe`. The CLI is `origin-cli.exe`.
- **Ubuntu 24.04 x64** — use a desktop session with a file portal and `libxkbcommon0`. Set up media processing and playback in the app or install `ffmpeg` and `libmpv2` separately. Extract with `tar -xzf` and run `./Origin`. The CLI is `./origin`. The launcher uses a local `libonnxruntime.so` when included. For the CLI set `ORT_DYLIB_PATH` to its absolute path.
- Use an empty test catalog by setting `ORIGIN_DESKTOP_DB` to an absolute path in a writable folder. The app can read and write the normal user catalog if this variable is omitted.

**Core** archives include the desktop, CLI, Linux launcher where applicable, an optional model downloader, setup instructions, build metadata and license notices. No AI models, databases, user files or third-party runtime packages are uploaded. The desktop can set up media processing, playback and AI models. For manual installation, put FFmpeg and ffprobe on PATH and supply libmpv ABI 2 for playback (on Windows place `libmpv-2.dll` beside Origin.exe). For manual configuration, use ONNX Runtime with API 23 support and the corresponding model directories. The repository's docs/VISION.md, docs/SOUND.md and docs/DESKTOP.md cover model setup. The core build alone supports catalog and filename checks.

**Private** archives include local SigLIP 2, CLAP and multilingual models with ONNX Runtime. Windows includes FFmpeg, ffprobe and libmpv and can include whisper.cpp. Linux uses the system media libraries. OCR and speech require their respective workers. Keep private archives local pending distribution and license review.

## Optional Python setup for the CLI and manual installations

Install FFmpeg and ffprobe first. For visual indexing and search, run the following from the extracted core folder in a Python 3.12 virtual environment. The downloader fetches about 393 MiB from Hugging Face. It runs only when you invoke it. Keep the folder in a writable location.

```sh
python -m pip install onnxruntime==1.23.2
python fetch_vision.py .
```

For sound effects, run `python fetch_vision.py . --models sound` (about 593 MiB). For multilingual matching of indexed OCR and speech, use `--models language`. This pack does not transcribe audio or run OCR. Select all three with `--models vision sound language`. Only the requested packs are fetched. Existing verified files are reused.

To audit the selected packs without a network connection or changes to disk, run `python fetch_vision.py . --models vision sound language --check`. Omit any packs you did not install. A missing or mismatched file produces a nonzero exit code. Move aside a damaged file before retrying the download.

## Start with AI enabled

In the same Python environment, run `python start_ai.py` on either platform. The launcher looks for the runtime beside the app, then at `ORT_DYLIB_PATH`, then in the installed onnxruntime package. It configures only the child process. It never downloads files. Use `python start_ai.py --check` to see the paths or `python start_ai.py --cli --version` to run the packaged CLI. The path check does not load the library or test model compatibility.

If you prefer to run the native binary directly, configure the runtime manually.

**Windows PowerShell**

```powershell
$env:ORT_DYLIB_PATH = python -c "from pathlib import Path; import onnxruntime as o; print(Path(o.__file__).parent / 'capi' / 'onnxruntime.dll')"
.\Origin.exe
```

**Ubuntu**

```sh
export ORT_DYLIB_PATH="$(python -c 'from pathlib import Path; import onnxruntime as o; print(next((Path(o.__file__).parent / "capi").glob("libonnxruntime.so.*")))')"
./Origin
```

Keep the variable set when launching directly from a new terminal.

## Try a search

Choose **Add folder** and start with a small folder containing photos or short clips. Wait for indexing, then use **Scenes** or **Use image**. Leave **Skip scene scan** off to find moments beyond the first frame. If a previous import stopped before visual indexing, refresh that source after installing the model. For the CLI, pass `--model-dir ./siglip2` for vision and `--model-dir ./clap` for sound.

See the [desktop guide](https://github.com/thebriantech/origin/blob/v0.1.0-alpha.1/docs/DESKTOP.md) and [sound setup](https://github.com/thebriantech/origin/blob/v0.1.0-alpha.1/docs/SOUND.md) for optional features. The private model pack is kept off GitHub.

## Building from the repository root

Use a native x64 Rust toolchain, a C compiler and Python 3.11 or later. Build the standard binaries without the screenshot-only ui-smoke feature.

```sh
cargo build --release --locked -p origin-cli -p origin-desktop
python scripts/package-dev.py --out target/archives
```

For local testing only, add `--private-pack PATH`. The pack directory must contain the siglip2, clap and multilingual directories, ORT-LICENSE and ORT-ThirdPartyNotices.txt. On Windows use the existing desktop pack described in docs/DESKTOP.md. On Ubuntu include the actual ONNX Runtime shared object as libonnxruntime.so. Packaging selects known files individually and refuses to replace an archive. Never publish the private pack or upload a folder containing test catalogs.
