# Local visual retrieval

The default `ORIGIN_DEVICE=auto` tries available ONNX providers in order (CUDA, DirectML, Core ML, OpenVINO GPU, ROCm), then CPU. Force a preference with `cuda`, `directml`, `coreml`, `openvino`, `rocm` or `cpu`. Each requires a compatible local runtime and driver. The portable Windows CPU package cannot enable hardware providers by itself. Registration and model initialization failures fall back to CPU. Unsupported graph operators may still run on CPU. `ORIGIN_THREADS` sets CPU intra-op threads per session (1–32, default half of the available logical CPU count, rounded down and clamped to 1–6).

Origin can rank local photos and sampled video scenes from a description or a saved image. Searches run locally without a network connection. The prototype returns candidates even if the true source is absent. Inspect the file and timestamp before using a result.

## Setup

Build with `cargo build --locked --release` and add `target/release` to the current PATH. Install FFmpeg and ffprobe for indexing and sampling. The Rust CLI loads a native ONNX Runtime library only for `embed` and `search`. Python is one way to provision it. Use a Python 3.12 virtual environment for these commands.

```sh
python -m pip install onnxruntime==1.23.2
python scripts/fetch_vision.py models
```

The [downloader](../scripts/fetch_vision.py) requests about 393 MiB from Hugging Face and verifies SHA-256 before installing each file. Existing mismatched files stop setup. The CLI checks the weights and tokenizer it uses on every load. Keep the runtime and model directories in trusted locations outside media folders. Do not commit the models or a personal catalog.

Windows PowerShell

```powershell
$env:ORIGIN_MODEL_DIR = (Resolve-Path models/siglip2).Path
$env:ORT_DYLIB_PATH = python -c "from pathlib import Path; import onnxruntime as ort; print(Path(ort.__file__).parent / 'capi' / 'onnxruntime.dll')"
```

Linux

```sh
export ORIGIN_MODEL_DIR="$PWD/models/siglip2"
export ORT_DYLIB_PATH="$(python -c "from pathlib import Path; import onnxruntime as ort; print(next((Path(ort.__file__).parent / 'capi').glob('libonnxruntime.so*')))")"
```

You can also set `ORT_DYLIB_PATH` to the absolute path of a trusted 1.23.2 CPU library and pass `--model-dir models/siglip2` instead of setting the model environment variable. Windows x64 and Ubuntu x86-64 were tested. macOS and GPU execution are untested.

## Search a small folder

Replace the two example paths with local paths. Keep the database outside the folder being indexed. The first write upgrades v1 and v2 catalogs to v3. Older binaries reject v3.

```sh
origin index "/path/to/gallery" --db demo.db
origin sample "/path/to/gallery" --db demo.db
origin embed --db demo.db
origin search --text "một con mèo vằn" --db demo.db --limit 3
origin search --text "a striped cat" --db demo.db --limit 3
origin search --image "/path/to/crop.png" --db demo.db --limit 3
```

- Run `index` and `sample` per folder. Run `embed` once across the catalog. It reads JPEG, PNG and WebP stills and selected video previews. Audio is skipped. Unsampled videos are counted separately. An asset error gives a nonzero exit code. Rerun after fixing it.
- Each completed vector is a checkpoint. Repeating `embed` loads the model but skips inference for completed rows. Evicting a preview preserves the vector. For missing previews without vectors, Origin replays the video once and checks the selected timestamps and dHashes. Reconnect the original drive for this step. A sample refresh replaces the sample IDs and clears their vectors.
- Search reads the last indexed state, including disconnected drives. Rerun `index` after edits, then `sample` and `embed`. Use `index --verify` if size and modification time might be unchanged. Only ready assets with a matching digest and model revision participate.
- Results are JSON lines ordered by cosine similarity. Each has `asset_id`, `root_id`, absolute `path`, `score` and, for video, `sample_id`, `pts_us` and rounded `at_ms`. Stills have null timing fields. Use `thumbnail` with a cached sample or `frame` with the original video. The limit is 1–100 sources, default 5. Only the strongest frame per video is returned. The score has no calibrated probability interpretation.

## Refine an image match

```sh
origin search --db demo.db --image crop.png --refine --limit 3
```

The default search reads stored vectors. With `--refine`, Origin also reads up to six original files, even with `--limit 1`, so a competing match can be detected. The display limit applies after reranking. No catalog migration or re-embedding is needed. Text search cannot use this flag.

For video the decoder seeks up to eight seconds before the best sample and stops up to eight seconds after it. The matcher sees frames at least 99 ms apart, preserving actual playback timestamps. An indexed scene outside this window or a source ranked seventh or lower can still be missed. High-resolution clips, long keyframe intervals and network mounts add latency.

The Rust matcher searches translations and uniform scale at a fixed aspect ratio. It compares RGB patch means at 6 × 6 and then 24 × 24 resolution. These are experimental thresholds. At least three quadrants of the query need local detail. A match requires mean clipped error at most 15 and at least 75% of cells within 20 RGB intensity levels on average. Supported matches sort by ascending error, with other candidates in their initial order. The original cosine `score` remains unchanged. Do not re-sort the results by that field.

| refinement.status | Interpretation |
|---|---|
| `refined` | The local patch check found support. This is a candidate, without a provenance guarantee. |
| `ambiguous` | Multiple supported files are within one error unit of the best, or supported frames within 0.5 error units span more than 500 ms. Compare versions or inspect the surrounding shot. |
| `inconclusive` | The query lacks detail or the pixel check has insufficient support. The original timing remains. |
| `unavailable` | An original was offline, changed, or could not be decoded. The catalog result remains available. |
| `not_checked` | The hit was outside the shortlist. |

`refinement.initial_rank`, `initial_sample_id` and `initial_pts_us` preserve the original match. When the time changes, `sample_id` becomes null to avoid presenting the wrong thumbnail. Use the returned `at_ms` with `frame`. An ambiguous timestamp is one representative location. Evidence includes the normalized source region [left, top, width, height], error, fraction of matching cells and a time ambiguity flag. For inconclusive hits this region is only a hypothesis.

Test with `cargo test --locked -p origin-cli --test refine` and the model check below. The former uses a known VFR frame, a misleading candidate order, duplicate stills, blank input, changed media and simulated disconnection. The latter checks a repeated shot on a real encoder. Arbitrary rotation, perspective, strong color grading and heavy overlays remain open experiments. The negative-query gate in [EVALUATION.md](EVALUATION.md) still applies before showing a verified badge.

## Baseline and tradeoffs

The optional pack uses [SigLIP 2 Base](https://huggingface.co/google/siglip2-base-patch16-224) with [quantized ONNX encoders](https://huggingface.co/onnx-community/siglip2-base-patch16-224-ONNX/tree/dedd1e35000301332db9d8d769b3c0f9d5af72ad) with a shared visual session per desktop import. It applies image orientation, triangle resize to 224 × 224 and RGB normalization to [−1, 1] in NCHW order. The pinned tokenizer receives trimmed lowercased text directly, appends EOS and right-pads to 64 tokens. Longer queries fail. There is no translation, OCR or speech recognition.

Origin stores the revision and preprocessing key with each 768-dimensional L2-normalized vector. The little-endian FP32 payload costs 3,072 bytes per image or frame before SQLite overhead. Search scans all matching vectors with exact dot products. Runtime increases with vector count. Every CLI call starts a new process, verifies files and loads the requested encoder. Larger libraries need separate throughput and latency testing.

### Small model comparison

The [benchmark](../benchmarks/vision.py) uses 12 [scikit-image examples](https://scikit-image.org/docs/stable/api/skimage.data.html), one manually paired prompt per image in each language and a center crop retaining 60% of each side. Each query ranks all 12 images. Counts show correct first results out of 12. Times are median warm preprocessing and inference per input in Python, excluding session startup, file decoding and retrieval.

| Quantized configuration | Crop | English | Vietnamese | Vietnamese top 3 | Image ms | Text ms | RSS MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| SigLIP 2 Base | 12 | 12 | 12 | 12 | 343.11 | 104.94 | 555.6 |
| [CLIP ViT-B/32](https://huggingface.co/Xenova/clip-vit-base-patch32/tree/6b7c523703ae26e39be4b03774966f8571c7f523) | 12 | 12 | 1 | 2 | 107.16 | 14.86 | 256.7 |
| Same CLIP vision + [multilingual text](https://huggingface.co/sentence-transformers/clip-ViT-B-32-multilingual-v1/tree/58edf8cada9e398793dca955574a48cbb7f18be2) | 12 | 12 | 11 | 12 | 104.16 | 10.09 | 330.2 |

Windows x64, Xeon E5-2673 v3, ONNX Runtime 1.23.2 CPU, two intra-op threads, one process per configuration. Each input group gets one warm-up. RSS is a snapshot after encoding and includes Python, models and decoded images. The multilingual configuration uses the AVX2 text export with masked mean pooling and the supplied dense projection. The two CLIP rows share the same visual model. Small timing differences between them can come from system load.

SigLIP 2 is the first experimental pack because it got every direct Vietnamese query right in this run. Multilingual CLIP was much faster and ranked the brick wall third for *bức tường gạch*. One miss on a small set of distinct subjects is weak evidence. Keep this alternative for a larger test with similar takes and negative queries. [MobileCLIP-S0 terms](https://huggingface.co/apple/MobileCLIP-S0/blob/main/LICENSE) limit use to research and exclude product development, so it was excluded. Recheck licenses and notices before distributing any weights.

### CLI validation

On both tested systems [the end-to-end check](../benchmarks/vision_smoke.py) indexed four stills and a three-shot H.264 video. A zero-byte JPEG budget forced decoding from source. Seven vectors were written and all seven skipped on rerun. Both cat descriptions and the cropped reference ranked the correct clip first at 1,000 ms. A Vietnamese coffee query returned the still. The stereo motorcycle pair occupied the top two spots for the left crop. Their scores were close (0.9516 vs 0.9455 on Windows, 0.9472 vs 0.9400 on Linux). This is a reason to verify similar candidates before claiming an exact source.

On a separate Windows run with adaptive sampling and cached previews, all five source ranks for each of the four still queries agreed with NumPy dot products on the stored vectors. Maximum absolute score difference was below 0.000001. This checks ranking arithmetic. The small fixture cannot measure real-world accuracy, false positives or TB-scale performance.

### Reproduce

Use the environment above. The model comparison downloads additional weights. Set `OPENBLAS_NUM_THREADS=1` for the comparison. The smoke test needs FFmpeg with libx264 and a new gallery directory. Run without Python's `-O` flag so assertions are active.

```sh
python -m pip install numpy==2.3.5 Pillow==13.0.0 psutil==7.2.2 tokenizers==0.22.2 safetensors==0.8.0 scikit-image==0.25.2
python scripts/fetch_vision.py models --benchmark
python -c "import skimage; from pathlib import Path; print(Path(skimage.__file__).parent / 'data')"
```

Replace `DATA` with the printed directory. On Windows append `.exe` to the executable path.

```sh
python benchmarks/vision.py models DATA siglip2
python benchmarks/vision.py models DATA clip
python benchmarks/vision.py models DATA multilingual
python benchmarks/vision_smoke.py target/release/origin smoke/vision/gallery --prepare DATA
```

Omit `--prepare DATA` to reuse a generated gallery with its sibling query images. The standard Rust test suite requires neither the model pack nor ONNX Runtime.

## Search memory and freshness

Repeated searches share one immutable visual matrix per process. The first query loads full-precision vectors in blocks of 32 and later queries score every vector in parallel. Per-asset maximums and ties use the same order as streaming SQLite search. The result rows and refinement metadata share one SQLite snapshot. A committed catalog change, a different catalog or a different model invalidates the cache. Name filters use a separate projection of lowercase paths, IDs and filter fields. Full JSON and thumbnails are loaded for the requested page.

The default visual cache budget is the smaller of 4 GiB and one eighth of physical memory. The limit is also capped at a third of free memory at build time. Set `ORIGIN_VECTOR_CACHE_MIB=0` to use streaming SQLite ranking or supply a smaller budget in MiB. Systems without a memory probe use a conservative 256 MiB budget. A million vectors of 768 float32 values take about 2.9 GiB of cache. Process peaks can include another 256 MiB of read-only SQLite mappings, model sessions, name data and query buffers. When the matrix does not fit, Origin falls back to streaming. Name projection falls back to streaming after two million entries or 64 MiB of path data. Idle caches expire after roughly 90–105 seconds.
