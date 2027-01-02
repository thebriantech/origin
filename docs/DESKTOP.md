# Windows desktop test build

The native Rust desktop uses Iced with tiny-skia and CPU inference. The MVP is a local test build for Windows x64. It does not require a GPU, a browser, Python or an account at runtime.

## Appearance

Use the sun or moon beside Origin or in the inspector to switch between dark and light. The app starts in dark mode and saves the choice in `Origin/appearance.txt` under the user's configuration folder. This setting applies across catalogs. Missing or unreadable preferences fall back to dark. UI smoke builds accept `ORIGIN_TEST_THEME=light` or `dark` to preview a theme without changing the saved choice.

## Using Origin without models

Browse your library and choose **File name** (Ctrl+2) to search paths. **Words** also finds literal text that has already been indexed. Neither needs a model download.

Hover over a yellow **ⓘ** for an explanation, then click it to open the relevant setup screen. Trying an unavailable search also opens setup. Press Escape to return to your results. Downloads start only when you choose to install. See [download sizes and system prompts](BUILDS.md).

- **Scenes**, **Use image** and clipboard search use SigLIP 2. **Sound AI** and **Index audio from videos** use CLAP. **Find sound** compares a reference directly with one recording using media tools.
- **Words** groups three independent options. OCR reads visible text, Whisper transcribes speech and the multilingual model ranks existing text by meaning. Enable OCR or speech for imports and refresh previously indexed folders. You can leave the other options off.
- **Add folder** checks for FFmpeg and ffprobe. For audio and video, click the filename to inspect a result even if the player is missing. Choose playback setup to add libmpv.

## Try a local folder

1. Launch `Origin.exe` in the test folder. Use **Add folder** to index a small folder of images, videos or sound effects. The optional **Load demo** button indexes the adjacent Demo folder on request.
2. Keep browsing with **All media** or search committed results during imports. Origin reads and hashes new files, samples video scenes and embeds photos and frames on a background thread. During discovery the app shows the number of files found. The progress bar then counts completed files separately for metadata, first-frame previews, early image and poster search, video sampling and scene indexing, including cached and failed files. A single long video may take much longer than a photo. The circular arrow beside a source rescans that folder. Use separate, non-overlapping folders.
3. Select **Scenes**, enter an English or Vietnamese description and press Enter or **Search**. The selected mode controls both actions. Choose **File name** for a literal substring in the relative path, including sound files. On Windows, press **Ctrl+V** or click the clipboard icon to search a copied bitmap. The temporary query file is removed after the search. **Use image** accepts a saved screenshot or crop and checks the top visual candidates against the originals. See [visual matching](VISION.md).
4. **Find sound** asks for a WAV, FLAC or MP3 reference (20 ms to 10 s), then one recording or video. It scans the first audio track and displays at most one candidate above a correlation threshold of 0.35. It works without indexing that file. Speech and background sounds can cause misses and false matches. See [the experiment](SOUND.md#overlapping-soundtrack-experiment).
5. Click a video thumbnail or waveform to play the entire file inside Origin. **All media** and filename searches start at zero. Time-based results start at the match. Click a filename to inspect a still frame or waveform before playing. Click a photo for a larger view. **Back** returns to the same results. Hover over the folder name to see the full directory. The overlapping squares copy the source path and the folder icon reveals the file.

### Search and navigation

Use Ctrl+F to focus search. Ctrl+1 through Ctrl+4 select **Scenes**, **File name**, **Sound AI** and **Words** respectively. Switching modes keeps your text, except for a standalone media filter when leaving file search. Press Enter to run the selected search. The image and clipboard actions run a visual search directly.

The gallery adapts from two to six columns. In the browser the play badge shows duration when available. For matched scenes, words and audio it shows the playback position instead. The filename opens the inspector. Hover over a shortened name to see the full path.

### Video skimming

Rest the pointer on a video thumbnail to cycle silently through up to 12 cached scene images. Move horizontally across it to choose a frame. The Preview badge shows the actual time. Moving the pointer leaves the playback start unchanged. Use the viewer timeline to choose a different start. Skimming uses the local catalog only. Videos without cached scene JPEGs keep their normal thumbnail.

### File details

Open a result by filename to see its format, size, dimensions, duration, codecs, rotation and full location when available. **Saved in library** describes the indexed snapshot, which may differ from an edited original until you refresh the folder. **Source file** is used for files outside the catalog. **Hide details** gives the preview more space. **File details** restores the panel. The viewer reuses the media probe while you seek. Close and reopen it after replacing a file.

### Playback

Move the pointer over a video to show the playback controls. Click the center or the surrounding video to play or pause. The left and right circular arrows skip 10 seconds backward or forward while preserving the playback state. The controls disappear when the pointer leaves the video or after 2.5 seconds of inactivity during playback. These controls also work in fullscreen.

Use **Play**, **Pause**, the volume slider, **Mute** and **Fullscreen**. At the end, **Replay** starts from zero. **Space** toggles playback, **Left** and **Right** seek five seconds, **M** toggles sound and **F** toggles fullscreen. **Esc** exits fullscreen first and then closes the viewer. Closing the viewer stops playback. A waveform represents an excerpt even when playback continues through the entire file.

Origin uses libmpv with software decoding. It renders video at up to 1280 × 720, preserving aspect ratio, and keeps only the latest frame for display. The original is unchanged. If the runtime fails, choose **Open in system player** to open the original using its file association.

### Timeline

Open a result by filename. Click a frame in the filmstrip or drag the slider. The main preview follows the nearest cached scene while dragging and displays its actual timestamp in the footer. On release Origin requests the original frame. If you seek again during decoding, only the latest position remains queued. **Return to match** restores the original result position. For a result at zero the button reads **Start**. Without cached frames the slider still seeks on release. Disconnected originals can only show cached images.

### Sound AI

Place the [CLAP pack](SOUND.md) in `clap` beside the executable or set `ORIGIN_CLAP_DIR`. Refresh a folder to index standalone sounds. Choose **Sound AI**, type a description (English currently works best) and press Enter. Clear the field and click **Use sound** to pick a reference. Select a waveform to audition the matching window. Use **Find sound** for precise matching in a single file. Enable video audio under **Import options** or with `index-sounds --videos` in the CLI.

### File filters

Pick Videos, Images or Audio, then combine filters in **File name**. For example, `kind:video ext:mp4 min:5 max:90 height:1080 intro` finds MP4 paths containing “intro” lasting 5 to 90 seconds with a minimum stored height of 1080 pixels. Use the × button beside a source (**Remove from library**) after the queue is empty to forget a source and its cached data without touching originals.

### Import options

Open **Import options** in the sidebar. Click a row to change a setting. Origin saves preferences for the current catalog automatically. An import already in progress keeps its settings. Each queued folder uses the preferences in effect when it starts. Choose **Refresh folders** to apply your choices to online folders already in the library.

Under **What to index**, turn off **Scan video scenes** for faster imports that use video posters. **Index audio from videos** includes ten-second soundtrack windows in Sound AI. Select **Set up** beside a missing feature, follow its installation steps and choose **Enable for imports**. Press Escape to return to the options, then Escape again to return to your results.

Under **Background activity**, **Reduce disk load** limits file hashing to one worker instead of two. **Auto-refresh folders** checks online sources every five minutes while Origin is open and idle. It is opt-in and uses polling. Folder identity checks protect missing or replaced drives. Only OS-mounted folders are supported.

**Read text (OCR)** indexes photos and sampled video frames. Windows uses the installed profile OCR languages. Other platforms need Tesseract in PATH with `ORIGIN_OCR_LANG` such as `eng+vie`. **Transcribe speech** uses [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and a multilingual model. For a manual installation, put the executable, libraries and `ggml-tiny.bin` under `whisper` next to the app or set absolute paths in `ORIGIN_WHISPER` and `ORIGIN_WHISPER_MODEL`. Temporary mono audio and transcripts are removed after each file. These workers stop between files or OCR frames. Their results are stored in the private local catalog. Use **Words** for case-insensitive literal search, with optional double quotes. Prefix a query with `~` to rank OCR and speech lines across languages, e.g. `~một chiếc xe qua cầu`. Semantic scores are similarities. The result keeps its original text. The same syntax works in CLI `search-words` and MCP `search_words`.

The optional [multilingual pack](https://huggingface.co/sentence-transformers/clip-ViT-B-32-multilingual-v1/tree/58edf8cada9e398793dca955574a48cbb7f18be2) uses `tokenizer.json`, `2_Dense/model.safetensors` and `onnx/model_quint8_avx2.onnx` from that revision. Set `ORIGIN_LANGUAGE_DIR` to the pack directory or put it in `multilingual` beside the executable. Refresh with OCR or speech enabled after adding the pack. Origin saves one independent vector per recognized line, truncated to 128 tokens. Literal matching retains the full text. Run `cargo test --locked -p origin-vision english_vietnamese_retrieval -- --ignored` with the pack and runtime configured for a small paired-language check.

### Managing imports

Each catalog has a private SQLite queue beside it with the suffix `.jobs`. Only one window owns that queue. Imports run one folder at a time. **Pause** retains the job across restarts. **Resume** rechecks the source, skips unchanged media and continues from completed files and committed vectors. It can repeat part of the current clip. **Cancel** removes the job and keeps completed data. Closing the app leaves active work queued for the next launch. Reconnect an unavailable drive and choose **Retry**.

The catalog lives in `%LOCALAPPDATA%\Origin\desktop.sqlite3`, separate from the default CLI catalog. Override it with an absolute path in `ORIGIN_DESKTOP_DB`. The database contains private paths, vectors and previews. Keep it outside indexed folders. Older media remain indexed until a rescan. Copying or moving the app does not relocate this catalog.

## Build for local testing

Use a Windows Rust toolchain, a C compiler, and FFmpeg with ffprobe in PATH. Get a trusted Windows x64 libmpv build from the [mpv installation page](https://mpv.io/installation/). The mpv-dev archive contains libmpv-2.dll. Follow [vision setup](VISION.md) for the pinned SigLIP 2 files and ONNX Runtime 1.23.2 CPU package. From the repository root in PowerShell 7, run the following.

```powershell
$runtime = python -c "from pathlib import Path; import onnxruntime as ort; print(Path(ort.__file__).parent / 'capi')"
./scripts/windows-mvp.ps1 -Destination ./smoke/Origin -Runtime $runtime -Model ./models/siglip2 -MpvLibrary C:\tools\mpv\libmpv-2.dll
./smoke/Origin/Origin.exe
```

For all search modes, add `-Clap ./models/clap -Language ./models/multilingual -Whisper ./whisper/bin/Release -WhisperModel ./whisper/ggml-tiny.bin` to the packaging command. The script includes `origin-cli.exe` for [MCP](MCP.md). Run `origin-cli.exe` with `ORT_DYLIB_PATH` set to the bundled runtime and `--model-dir` pointing to the appropriate model directory.

The script needs a fresh destination. It copies binaries and model data locally. It does not include user data, sample media or a database. Keep the folder together. This is an unsigned developer build. Keep this bundle private. The [public core archives](BUILDS.md) exclude the models and external runtimes.

For embedded playback, set `ORIGIN_MPV_LIBRARY` to an absolute library path or install the runtime beside the executable on Windows or as `libmpv.so.2` on Ubuntu. Run `cargo test -p origin-player -- --ignored` with FFmpeg and libmpv to check pause, seek, replay and audio without speaker output.

For development, `cargo run --locked -p origin-desktop` also works with the CLI model and runtime environment variables. To exercise the renderer with a separate test catalog, enable the optional feature below. Use a new snapshot file on each run. Set `ORIGIN_TEST_WINDOW=small` or `wide` to exercise the 940×580 or 1440×850 layout in this test build. For video QA, set `ORIGIN_TEST_HOVER=1` on a results page whose first video has multiple cached scenes, or use `ORIGIN_TEST_INSPECT=1` to open the first result. In the inspector, add `ORIGIN_TEST_SCRUB=1` for a drag preview or `ORIGIN_TEST_JUMP=1` for a seek to one third of the duration. Alternatively use `ORIGIN_TEST_PLAY=11200` to capture the first video after 11.2 seconds of media time. Choose a longer file for this check or set `ORIGIN_TEST_PLAY=end` to capture the Replay state. With `ORIGIN_TEST_PLAY`, set `ORIGIN_TEST_OVERLAY=paused`, `playing` or `fullscreen` to capture the video controls. The ui-smoke build uses a silent audio output. The test build closes after saving the first completed job. It also accepts `ORIGIN_TEST_TEXT`, `ORIGIN_TEST_IMAGE` or a pair of `ORIGIN_TEST_SOUND` and `ORIGIN_TEST_TRACK` in place of the folder.

```powershell
$env:ORIGIN_DESKTOP_DB = "$PWD/smoke/desktop-test.db"
$env:ORIGIN_TEST_FOLDER = "$PWD/smoke/gallery"
$env:ORIGIN_SNAPSHOT = "$PWD/smoke/gallery.png"
cargo run --locked -p origin-desktop --features ui-smoke
```

## Limits

Desktop text search hides SigLIP 2 cosine scores below 0.070. **Show weak** restores those candidates from the top twelve. The cutoff kept eight known English and Vietnamese matches and hid the top result for six of seven absent descriptions in a small demo check. An unrelated space shuttle query still passed. This is a display heuristic, not a calibrated probability. CLI ranking and image queries remain unfiltered.

Visual search scores every vector. The first query builds an in-memory matrix when it fits. Its default budget is the smaller of one eighth of physical RAM and 4 GiB. Set `ORIGIN_VECTOR_CACHE_MIB` to override this budget, or use zero for streaming. The budget is always capped at one third of available memory. Other memory, including model weights and SQLite pages, is separate. Systems without a memory estimate assume 2 GiB total and 1 GiB available. Catalog commits invalidate the cache. Idle entries expire after roughly 90–105 seconds. A one-shot CLI process cannot reuse the matrix across invocations.

Identical files keep independent search results. The importer can reuse posters and visual vectors from matching SHA-256 copies with the same encoder. Scene reuse also requires matching sampling policy, timestamp and frame hash. It still reads new sources for hashing. Matching video copies can reuse an entire sample set when the sampling policy matches and the requested JPEGs are available. Each copy gets independent records. Explicit sampling refresh bypasses reuse.

The gallery loads twelve items per page. Name filters scan cached lowercase paths and metadata, loading full details for the requested page. Above two million entries or 64 MiB of paths, they fall back to streaming. Visual similarity is a ranking score. It cannot prove provenance. Sound and language searches return ranked candidates even for absent queries. Test the exact phrase without a prefix to search recognized text literally. CPU testing covers Windows x64 and Ubuntu x64 under Xvfb. GPU, iGPU and native Wayland checks remain open. [macOS testing is deferred](COMPATIBILITY.md).
