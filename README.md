<p align="center">
  <img src="assets/brand/origin.png" width="112" height="112" alt="Origin logo">
</p>
<h1 align="center">Origin</h1>
<p align="center">Find the original image, video frame or sound effect in your local media library.</p>

**[Download v0.1.0-alpha.1](https://github.com/thebriantech/origin/releases/tag/v0.1.0-alpha.1)** · [Setup](docs/BUILDS.md) · [Changelog](CHANGELOG.md)

Index local media, find exact copies, sample videos and [search images and scenes](docs/VISION.md) by text or reference image. Search [sound effects](docs/SOUND.md) by description or example, inspect a timeline and find OCR or speech with literal or multilingual queries. Connect an agent via the [read-only MCP server](docs/MCP.md).

**macOS is untested.** We have not built or tested Origin on Apple Silicon or Intel Macs. Current [builds and tests](docs/COMPATIBILITY.md) cover Windows x64 and Ubuntu x64 only.

## Try the desktop

Extract the unsigned core archive and launch `Origin.exe` on Windows x64 or `./Origin` on Ubuntu 24.04 x64. On current development builds you can browse your catalog and search by file name without models. Hover over a yellow **ⓘ** to see what a feature needs. Click it to set up that feature, or open **AI models** for all models and tools. Choose **Add folder** for new media or **Refresh folders** to apply a new model to existing files. The [published alpha.1](https://github.com/thebriantech/origin/blob/v0.1.0-alpha.1/docs/BUILDS.md) predates this screen and requires manual setup. See the [desktop guide](docs/DESKTOP.md) for the other features. Add local folders, search by description, image or file name, locate a reference sound in one track and preview timed hits.

## Measure performance

The [benchmark suite](docs/BENCHMARK.md) measures real indexing and repeat scans in an isolated catalog. It also generates deterministic SQLite workloads for filename filters, exact vector search and concurrent readers. Compare results in an offline HTML report.

## Run the CLI

Install stable Rust with Cargo, a C compiler for bundled SQLite, and put `ffmpeg` and `ffprobe` on your PATH. The fixture generator needs FFmpeg with `-display_rotation` and the standard test sources. The CLI has passed tests on [Windows x64 and Ubuntu x86-64](docs/COMPATIBILITY.md#cli-validation).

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
| `index <folder>` | Create or update the persistent SQLite catalog and report file counts and bytes hashed. |
| `posters <folder>` | Cache video posters. Run `embed` for early photo and first-frame search before `sample` and a second `embed` for scenes. |
| `index-words <folder>` | OCR photos and sampled frames with Windows OCR or Tesseract. Add `--speech` for whisper.cpp transcripts instead. |
| `search-words <phrase>` | Find a literal phrase in original-language OCR and transcripts with source timestamps. |
| `sample <folder>` | Select frames from indexed videos. Use `--interval-ms 1000` for a fixed grid or `--asset-id ID` from `list` to try just one video. |
| `samples [--asset-id <id>]` | One JSON record per selection with the timestamp, reason, hash and cache size. |
| `thumbnail <sample_id> --output <new.jpg>` | Export a cached JPEG, even with the source drive disconnected. |
| `embed` | Encode photos and sampled video frames across the catalog. Requires the optional [vision pack](docs/VISION.md). |
| `search --text <description>` | Rank visual candidates, including direct Vietnamese and English queries. |
| `search --image <image>` | Rank candidates for a saved screenshot or crop. Both query modes support `--limit 5`. |
| `locate-sound <effect.wav> <track.mp4>` | Find the strongest candidate timestamp for a 20 ms to 10 s reference. A correlation below 0.35 returns null. Review the [mixed audio results](docs/SOUND.md#overlapping-soundtrack-experiment) before interpreting a hit. |
| `status` | One JSON line per source folder with availability and job counts. |
| `list [--duplicates]` | Stored locations, metadata, SHA-256 digests and errors. The optional filter shows all ready locations sharing a digest. |
| `scan <folder>` | One JSON line per readable image, video or audio file. Reports errors on stderr, continues scanning and exits with failure if any file failed. |
| `probe <file>` | JSON metadata including codecs, dimensions, rotation and timing where available. |
| `frame <video> --at-ms <ms> --output <new.png>` | A PNG preview up to 320 × 320 and the presentation time of the first frame at or after the requested offset. |

Use [`search --image crop.png --refine`](docs/VISION.md#refine-an-image-match) to compare a crop against the first six sources and look for a closer frame. This mode opens the original files. The default search remains available with disconnected drives.

Both `scan` and `index` consider JPEG, PNG, WebP, MP4, MOV, WAV, FLAC and MP3. Use `scan` for a one-time inspection. Its `source_id` is the absolute local path. The persistent catalog assigns an integer `asset_id` per location. Keep catalog files and paths private.

## Index a folder

After generating the smoke data above, run the following commands. The second index call should skip all four files and report zero bytes hashed.

```sh
cargo run --locked -- index smoke/gallery --db smoke/demo.db --workers 2
cargo run --locked -- status --db smoke/demo.db
cargo run --locked -- list --db smoke/demo.db
cargo run --locked -- index smoke/gallery --db smoke/demo.db
cargo run --locked -- list --duplicates --db smoke/demo.db
```

For a real library, build with `cargo build --release --locked`, then run `origin index "/path/to/media"` using the executable in `target/release`. By default the catalog lives in `Origin/library.sqlite3` under the user's local app data directory. To choose a different local disk, pass the same `--db` path to every catalog command. Use a dedicated .db, .sqlite or .sqlite3 file outside your media folders.

- Pick disjoint folders. Each new or modified file gets a metadata probe and a full streaming SHA-256 read. The first pass can be I/O intensive. `--workers` controls concurrent jobs (1–8, default 2). Progress goes to stderr and JSON goes to stdout.
- Repeat `index` after interruption or after adding files. It walks the folder again, skipping completed files with the same size and modification time. Use `--verify` to force a full read if those attributes may have been preserved during edits.
- A damaged file leaves a failed job and a nonzero exit code. Inspect `list` for errors. The next scan retries failures. Missing files retain their last metadata. Exact copies are kept at all locations. Nothing is deleted from your media folders.
- Run `status` to check disconnected drives. The catalog stays readable offline. Reconnect at the same path and rerun `index`. A different folder or drive at that path is rejected. Automatic remapping to new drive letters is pending.

## Sample indexed videos

After the indexing example, use the same folder and catalog. The first command detects changes and saves previews. The second prints the sample IDs. Replace `1` with a listed ID that has a nonzero thumbnail size.

```sh
cargo run --locked -- sample smoke/gallery --db smoke/demo.db
cargo run --locked -- samples --db smoke/demo.db
cargo run --locked -- thumbnail 1 --output smoke/shot.jpg --db smoke/demo.db
```

Repeat `sample` to skip completed videos. Changing the sampling mode replaces the prior selection for each successfully sampled clip. The default cache holds up to 256 MiB of JPEG data across all folders. Set `--cache-mib 0` to evict all cached JPEGs and keep the timestamps and hashes. Use `--refresh` with a larger budget to regenerate previews. See the [sampling benchmark and recovery details](docs/SAMPLING.md).

## Search by description or screenshot

Follow the [model setup and evaluation guide](docs/VISION.md) once. Use the same catalog as the index and sample commands above. For useful semantic results, try a small folder of photos and video first. The synthetic timestamp fixture mainly tests decoding.

```sh
origin embed --db smoke/demo.db
origin search --db smoke/demo.db --text "một con mèo vằn" --limit 3
origin search --db smoke/demo.db --image preview.png --limit 3
```

Each JSON line points to one candidate source. Videos include the best sampled timestamp. A high similarity score alone cannot establish provenance. The first catalog write upgrades older databases to schema v3. Back up a closed catalog before upgrading if you need to use an older binary again.

## Planned workflow

The editor adds a folder with photos, videos and standalone sound effects. Searching for *rain on a tin roof* in Images finds stills, Videos finds scenes and Sound Effects finds recordings to audition. A sound can also come from a video soundtrack. Each hit identifies the source file and, for timed media, the matching interval.

An editor has a cropped screenshot from an old export and several drives of original footage. They paste the screenshot into Origin. A result shows the matching frame, the file, the drive label and where to start playback. If several takes look alike, the editor can compare them side by side. If the drive is disconnected, the result shows which drive to reconnect.

The same index should answer a description like *a fishing boat passing under a bridge* or *thuyền đánh cá đi qua gầm cầu*. A local MCP client should be able to find the same moment and request a preview.

## Development

1. [Roadmap and first sprint](docs/ROADMAP.md) — scope, dependencies and acceptance criteria.
2. [Architecture proposal](docs/ARCHITECTURE.md) — index lifecycle, search, multilingual data and MCP.
3. [Evaluation plan](docs/EVALUATION.md) — test corpus, quality metrics and performance budgets.
4. [Desktop compatibility](docs/COMPATIBILITY.md) — Rust UI, target systems, software rendering and hardware tests.
5. [Sound retrieval experiment](docs/SOUND.md) — compare CLAP and waveform matching in a standalone Python benchmark. The Rust CLI also supports `index-sounds` and `search-sounds`.

The next experiments will test whether screenshot matching identifies the right shot among similar takes and whether the same desktop UI works with and without GPU acceleration.

## License

Origin's original code is licensed under [Apache-2.0](LICENSE). [Third-party libraries, models and runtime packages](THIRD_PARTY.md) retain their own licenses.
