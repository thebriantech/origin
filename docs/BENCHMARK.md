# Origin benchmark suite

Build a release binary with `cargo build --release --locked -p origin-bench`. Use an empty output location under an existing parent outside the source tree. Choose a different directory for each run. Origin refuses to overwrite an existing run.

## Real media

```sh
target/release/origin-bench index /media/library --out /tmp/first-scan
target/release/origin-bench index /media/small-set --out /tmp/deep-scan \
  --vision-dir models/siglip2 --clap-dir models/clap --scenes
```

Put FFmpeg and ffprobe on PATH. The default measures discovery, metadata, hashing and database writes with two workers. Add `--posters` for the first video frames, `--scenes` for adaptive clip decoding and `--tracks` with CLAP to include video soundtracks. Supplying the [vision](VISION.md) or [audio](SOUND.md) directory enables local ONNX inference and requires an absolute `ORT_DYLIB_PATH`. Scene sampling uses the desktop's 256 MiB thumbnail budget. Full video decoding uses half the logical CPU count, rounded down and clamped to 1–6 threads. In the sampling counts, `sampled` includes `reused` copies of complete sample sets. `decoded` counts frames actually decoded during sampling. `selected` includes results for all newly sampled files. Report the number of duplicate clips when comparing workloads. OCR and transcription are outside this workload.

The first pass starts with an empty catalog. Later passes reuse the index. Use `--passes 3` or `--workers 1` to change the defaults. A fresh database does not imply cold OS or NAS caches. `effective_mib_s` divides bytes hashed by the combined probe, hash and commit time. It is not raw storage bandwidth. Model loading is included in the enclosing stage. Check failures, skipped counts and measured media durations before comparing runs.

Each pass writes a checkpoint summary. `index.json` contains the combined report, including peak resident memory of this process on Windows and Linux, excluding FFmpeg subprocesses and GPU memory. Database bytes are measured after the pass. Keep catalogs, previews and logs private. Only share aggregate reports after review.

For a mounted NAS or Nextcloud folder, keep the database on a local SSD and record mount type and sync state separately. Reading cloud placeholders can trigger full downloads. Measure local, mounted and already synchronized media separately. A short run cannot validate sustained transfers, disconnect recovery or a multi-terabyte archive.

### Windows helper

Place [benchmark-windows.ps1](../scripts/benchmark-windows.ps1) next to `origin-bench.exe`. It expects the [Windows desktop pack](DESKTOP.md) in a sibling folder named `Origin-MVP`. Override the path with `-Runtime` as needed. Use an existing local directory for results. The helper runs two passes and writes an HTML report in a new timestamped directory.

```powershell
./benchmark-windows.ps1 -Source 'D:\Footage' -Mode Catalog -Vietnamese
./benchmark-windows.ps1 -Source 'D:\Small set' -Mode Full -Vietnamese
```

`Catalog` scans metadata and hashes only. `Preview` also indexes posters and photos with SigLIP. `Full` adds adaptive scene search and standalone audio with CLAP.

## Real indexing on controlled video files

```sh
origin-bench corpus --out /tmp/clips --clips 6 --seconds 10 --fps 24 --height 720
origin-bench index /tmp/clips/media --generated --out /tmp/controlled --scenes --vision-dir models/siglip2
```

The corpus command physically encodes MP4 videos. It cycles through a still frame, motion, and a color inversion every half second. Set `--pattern still`, `motion` or `cuts` for a single pattern. Use `--codec mpeg4` (default), `libx264` or `libx265` when available. Each clip carries an ID. Repeated patterns can share visual content. Generation is separate from the timed run. `--generated` labels the report, leaving the actual indexing path unchanged.

These files exercise real filesystem reads, SHA-256, ffprobe, decoding, adaptive sampling and optional image inference. They omit audio. Their compression, network behavior and visual diversity cannot establish performance on an entire archive. Check available storage before increasing the count or duration. Keep `fixture.json` with the measurements to reproduce the settings.

## Repeatable synthetic search

```sh
origin-bench generate --out /tmp/catalog --assets 10000 --vectors 100000 --seed 42
origin-bench search /tmp/catalog --queries 20 --out /tmp/serial
origin-bench search /tmp/catalog --kind name --queries 20 --out /tmp/names
origin-bench search /tmp/catalog --queries 20 --concurrency 4 --out /tmp/stress
```

Each path is a separate directory. Use only `--assets N` to test name filtering without vectors. Use only `--vectors N` for N stills. When vectors outnumber assets, the generator distributes samples across synthetic videos. Set the workload explicitly when comparing systems. One million 768-dimensional float vectors alone take 2.86 GiB before SQLite pages, metadata, indexes and temporary space. The generator writes directly to a new SQLite database. Check free space before large runs.

Search uses the production SQLite paths. A vector request generates a known stored query, times database opening, scoring and ranking, then checks the winning asset and sample. Name queries parse the desktop filter and use the same bounded path cache as the gallery. A process can reuse cached data across requests until the catalog changes or the cache expires. The first visual lookup can cost more than a streaming search. Set `ORIGIN_VECTOR_CACHE_MIB=0` to measure the streaming path. Neither path measures model inference, GUI latency, indexing throughput or retrieval quality. The seed controls both generation and query selection. Synthetic self-matches only validate lookup correctness.

The default is one serial warm-up, then 20 timed queries across one reader. Check `warmup_ms[0]` for the first lookup including cache construction. This does not flush OS file caches. Set `--warmup 0` for an unprimed first lookup. `--queries` is the total across readers. Throughput includes thread launch and result validation. Latency excludes those costs. `search.json` contains raw milliseconds and nearest-rank percentiles. With fewer than 100 samples P99 is the maximum, so increase the count for tail latency analysis.

## Offline reports

```sh
origin-bench report /tmp/first-scan /tmp/deep-scan /tmp/names /tmp/serial /tmp/stress --out results.html
```

Add `--vi` for Vietnamese. The HTML is self-contained. Each input must contain one `index.json` or `search.json`. The colored strip shows how the first indexing pass spent its time. Report files are created without overwriting previous results. Use a consistent build, provider, data set, worker count and machine, and avoid simultaneous jobs for controlled comparisons.

## Optional approximate-search experiment

For generated one-vector-per-still catalogs only, install NumPy and `usearch==2.26.6` in an isolated Python environment. Run `python benchmarks/ann.py /tmp/stills --threads 6`. The graph uses HNSW, float32 cosine similarity, connectivity 16 and construction expansion 128. Report recall against exhaustive top-12 using independent random queries. The experiment excludes database fetch and metadata hydration from graph latency. Graph construction is multithreaded, so results can vary across builds. Random high-dimensional vectors measure a stress case. Repeat on labeled, authorized media before making quality claims.
