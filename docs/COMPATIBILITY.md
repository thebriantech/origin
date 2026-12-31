# Desktop compatibility plan

**Status** — Windows x64 desktop and Ubuntu x64 X11 under Xvfb have been exercised with the CPU build. Native Wayland, physical Linux display and sound output, and GPU inference remain untested.

**macOS testing is deferred.** Neither the desktop app nor the CLI has been built or tested on Apple Silicon or Intel Macs. The current CI and packaging jobs cover Windows and Ubuntu only.

## Desktop checks

For the application code at `ce61106`, Windows passed 69 workspace tests and Ubuntu 24.04.4 LTS passed 68. Each default run skipped two libmpv tests and a model-dependent test. Windows screenshots covered a local library, playback through EOF, hover controls, light/dark views and fullscreen. The Ubuntu run used an isolated X11 server with a synthetic library, xdotool and the normal desktop binary. It covered filename search, pausing a video, stepping forward and back ten seconds, entering and leaving fullscreen, and switching themes. The test clip used silent audio. These checks do not establish physical device compatibility.

See [internal builds](BUILDS.md) for the archive contents. To repeat the Linux GUI check, run `bash scripts/test-linux-desktop.sh /path/to/extracted-folder /path/to/new-output` with the Ubuntu dependencies from the [desktop workflow](../.github/workflows/desktop.yml). The test creates an isolated catalog and saves only its synthetic GUI screenshots and diagnostics locally.

## CLI validation

Results at commit `df0030f` with locked workspace dependencies, including [sampling](SAMPLING.md), catalog migration and retrieval. The [real-model smoke test](VISION.md#cli-validation) ran separately on both CPU targets, including the repeated-scene ambiguity check.

| OS | Rust | FFmpeg and ffprobe | Workspace tests | Formatting and Clippy |
|---|---|---|---|---|
| Windows x86-64 | 1.101.0 | 9.1 | 29 passed | Passed |
| Ubuntu 24.04.4 LTS x86-64 | 1.95.0 | 6.1.1 | 29 passed | Passed |
| macOS | — | — | Untested | Untested |

To repeat the checks, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`.

The Ubuntu release build returned a 1200 ms preview for the 1050 ms variable-rate seek. A separate six-file sample included H.264/AAC video with a Vietnamese filename, two identical JPEGs, WebP, MP3 and FLAC. The CLI identified the two copies, ignored a directory symlink and skipped all six unchanged files on the second pass. The drive-disconnect tests simulate a path disappearing or being replaced. Physical hot-plug, large archives and GPU inference require separate tests.

Editors should be able to search, index, preview and reconnect drives without a dedicated GPU, a vendor SDK, Python or a local web server. A functioning OS desktop and display driver are still required. Start with [Iced](https://github.com/iced-rs/iced) because it offers [both renderers](https://docs.rs/iced_renderer/latest/src/iced_renderer/lib.rs.html) in one Rust UI. The prototype must demonstrate acceptable usability on integrated graphics and with software rendering.

## Initial targets

| Target for validation | UI acceleration candidates | Representative machines or sessions |
|---|---|---|
| Windows 11 x86-64 | D3D12 or Vulkan via wgpu | Intel and AMD integrated graphics, NVIDIA and AMD discrete, hybrid laptop, remote desktop |
| macOS arm64 (deferred) | Metal via wgpu | Apple Silicon with unified memory, Retina and external display |
| Linux x86-64, Ubuntu LTS first | Vulkan via wgpu | Mesa Intel and AMD, NVIDIA, both Wayland and X11 |

Record the exact OS build, hardware, driver and enabled backends in every report. Include the available Radeon R7 430 Windows machine as a separate legacy test. Assess Intel Macs, Windows ARM64 and Linux ARM64 separately before advertising support. These are starting points for testing, not minimum system requirements.

## Three independent choices

| Layer | Portable path | Acceleration and recovery |
|---|---|---|
| Window and gallery | Iced with tiny-skia | Try [wgpu](https://github.com/gfx-rs/wgpu) on a compatible adapter. On initialization failure, retry in software. Provide a persisted software mode and a proposed `--safe-mode` startup option for driver crashes. |
| Model inference | ONNX Runtime CPU with a supported model | Probe optional [execution providers](https://onnxruntime.ai/docs/execution-providers/) with a small input. On failure, recreate the session on CPU and retry that batch once. A missing accelerator must not block startup. |
| Decode and playback | FFmpeg software decoding | Validate the selected codec, profile and device on real frames. On failure, reopen in software at the last checkpoint. Offer a smaller preview or frame stepping for heavy streams. |

Treat each mode independently. A working graphics adapter does not guarantee an AI provider or hardware decoder. [FFmpeg's available acceleration list](https://ffmpeg.org/ffmpeg.html) describes build capabilities. Record what actually ran. Prefer bounded thumbnail caches and a small decode queue. On integrated GPUs measure shared memory pressure while indexing. No GPU-only shaders or textures should be required for basic search, result inspection or preview.

## O-07 · smallest useful desktop test

On each active platform, open an orientation-tagged photo, scrub a video and audition standalone sound effects (SFX) from their waveforms. Verify that a missing audio output device leaves search and visual previews usable and shows an actionable playback message.

1. Build the Rust core and native desktop on Windows and Ubuntu in CI. Run headless engine tests without creating a window. Record GUI and physical-device tests separately.
2. Display 10,000 fixture records in a virtualized thumbnail grid with search, keyboard navigation and a side preview. Reuse one design in both modes. Test Vietnamese IME, mixed scripts, focus, light/dark themes and display scaling at 100%, 150% and 200% where available.
3. Launch in auto and forced software modes. Simulate unavailable adapter, inference provider and hardware decoder separately. Confirm search and preview still work. Check the app can restart in safe mode without losing its index.
4. Test seek and scrub with a short authorized 1080p clip while indexing. Record cold start, idle CPU and RAM, peak working set, shared GPU memory where observable, P95 frame time, input delay and dropped frames. Repeat scrolling to check cache bounds. Keep the visual identity and controls consistent across renderers.
5. Check paste, file drop, screen capture and shortcut conflicts. Check [Linux screenshot portals](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Screenshot.html). If capture or global shortcuts are unavailable, keep in-app paste and file selection usable.
6. Install a release build on a clean machine without developer tools. After initial model setup, run the first demo offline. Record results per target as passed, degraded, failed or untested. Claim support only for observed configurations.

If Iced fails a required workflow, reproduce that failure with a second toolkit before switching. Compare with identical gallery data, decode settings and cache budgets.
