# Origin benchmark suite

Build a release binary with `cargo build --release --locked -p origin-bench`. Use an empty output location under an existing parent outside the source tree. Choose a different directory for each run. Origin refuses to overwrite an existing run.

## Real media

```sh
target/release/origin-bench index /media/library --out /tmp/first-scan
target/release/origin-bench index /media/small-set --out /tmp/deep-scan \
  --vision-dir models/siglip2 --clap-dir models/clap --scenes
```

Put FFmpeg and ffprobe on PATH. The default measures discovery, metadata, hashing and database writes with two workers. Add `--posters` for the first video frames, `--scenes` for adaptive clip decoding and `--tracks` with CLAP to include video soundtracks. Supplying the [vision](VISION.md) or [audio](SOUND.md) directory enables local ONNX inference and requires an absolute `ORT_DYLIB_PATH`. Scene sampling uses the desktop's 256 MiB thumbnail budget. OCR and transcription are outside this workload.

The first pass starts with an empty catalog. Later passes reuse the index. Use `--passes 3` or `--workers 1` to change the defaults. A fresh database does not imply cold OS or NAS caches. `effective_mib_s` divides bytes hashed by the combined probe, hash and commit time. It is not raw storage bandwidth. Model loading is included in the enclosing stage. Check failures, skipped counts and measured media durations before comparing runs.

Each pass writes a checkpoint summary. `index.json` contains the combined report, including peak resident memory of this process on Windows and Linux, excluding FFmpeg subprocesses and GPU memory. Database bytes are measured after the pass. Keep catalogs, previews and logs private. Only share aggregate reports after review.

For a mounted NAS or Nextcloud folder, keep the database on a local SSD and record mount type and sync state separately. Reading cloud placeholders can trigger full downloads. Measure local, mounted and already synchronized media separately. A short run cannot validate sustained transfers, disconnect recovery or a multi-terabyte archive.
