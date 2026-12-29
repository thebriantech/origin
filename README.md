<p align="center">
  <img src="assets/brand/origin.png" width="112" height="112" alt="Origin logo">
</p>
<h1 align="center">Origin</h1>
<p align="center">Find the original image, video frame or sound effect in your local media library.</p>

**Status — early Rust prototype.** Work starts with reading media and verifying frame timestamps. Search, the desktop app and MCP are planned.

## Run the prototype

Install stable Rust with Cargo and put `ffmpeg` and `ffprobe` on your PATH. The fixture generator needs FFmpeg with `-display_rotation` and the standard test sources. Tested on Windows x64 with FFmpeg 9.1.

From a fresh checkout, run these commands in the repository root.

```sh
cargo run --locked --example fixtures -- smoke
cargo run --locked -- scan smoke/gallery
cargo run --locked -- probe smoke/gallery/01.mp4
cargo run --locked -- frame smoke/gallery/01.mp4 --at-ms 1050 --output preview.png
cargo test --locked --workspace
```

Open `preview.png`. The clock in the frame should read **1.200**. The clip starts at 5 seconds in its container. Relative to playback, the frame at 900 ms is followed by one at 1200 ms. The CLI returns `requested_ms` and the actual `at_ms` separately. Use new paths for the fixture directory and preview each time.

| Command | Output |
| --- | --- |
| `scan <folder>` | One JSON line per readable image, video or audio file. Reports errors on stderr, continues scanning and exits with failure if any file failed. |
| `probe <file>` | JSON metadata including codecs, dimensions, rotation and timing where available. |
| `frame <video> --at-ms <ms> --output <new.png>` | A PNG preview up to 320 × 320 and the presentation time of the first frame at or after the requested offset. |

The scanner considers JPEG, PNG, WebP, MP4, MOV, WAV, FLAC and MP3. It launches ffprobe per file and keeps no persistent index. The temporary `source_id` is the absolute local path. Moving a file changes its ID. Remove private paths before sharing output.

## Planned workflow

The editor adds a folder with photos, videos and standalone sound effects. Searching for *rain on a tin roof* in Images finds stills, Videos finds scenes and Sound Effects finds recordings to audition. A sound can also come from a video soundtrack. Each hit identifies the source file and, for timed media, the matching interval.

An editor has a cropped screenshot from an old export and several drives of original footage. They paste the screenshot into Origin. A result shows the matching frame, the file, the drive label and where to start playback. If several takes look alike, the editor can compare them side by side. If the drive is disconnected, the result shows which drive to reconnect.

The same index should answer a description like *a fishing boat passing under a bridge* or *thuyền đánh cá đi qua gầm cầu*. A local MCP client should be able to find the same moment and request a preview.

## Development

1. [Roadmap and first sprint](docs/ROADMAP.md) — scope, dependencies and acceptance criteria.
2. [Architecture proposal](docs/ARCHITECTURE.md) — index lifecycle, search, multilingual data and MCP.
3. [Evaluation plan](docs/EVALUATION.md) — test corpus, quality metrics and performance budgets.
4. [Desktop compatibility](docs/COMPATIBILITY.md) — Rust UI, target systems, software rendering and hardware tests.

The first experiments test whether screenshot matching identifies the right shot among similar takes and whether the same desktop UI works with and without GPU acceleration. All platforms are targets pending testing.
