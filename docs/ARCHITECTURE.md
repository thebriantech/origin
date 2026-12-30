# Architecture proposal

These are initial choices for testing. M0 can replace any of them.

## One local engine

```text
Desktop / CLI / MCP adapter
             |
     Local engine (one writer)
       |              |
  Query service    Job queue
       |              |
  SQLite + FTS5    stills / frames / audio → encoders
       |              |                       |
       +------ preview cache      versioned vector store
       |                                      |
       +---------- asset + optional time -----+
```

Build the application in Rust. Use a shared Rust library for the desktop, CLI and MCP adapter. The desktop runs the engine in process without a web server. Keep windowing, capture and graphics dependencies out of the core. Start a [cross-platform Iced experiment](COMPATIBILITY.md) in M0. Keep Python optional for offline experiments and model conversion only.

Use FFmpeg/ffprobe and ONNX Runtime on CPU as the reference path. Start with exact dot products on normalized FP32 vectors and check against NumPy on small fixtures. Compare Rust-compatible vector stores against that reference before adopting approximate search. Keep SQLite authoritative for assets and jobs. Probe UI rendering, AI inference and decoding independently.

## Data lifecycle

1. Register a read-only source root and a library ID. Record a stable volume identifier where available, display label and relative path separately from the current drive letter or mount point. Require confirmation for ambiguous remounts. Store the index on local storage by default.
2. Discover files with an initial scan and periodic reconciliation. Treat watcher events as hints. Use size and modification time for cheap checks, then verify identity with a content digest before reusing records across moves. Keep distinct locations for identical copies.
3. Probe streams, record rotation, start time, time base and source timecode when available. Decode sequentially. Keep presentation timestamps instead of calculating position from frame count and nominal FPS. Report playback offsets separately from camera timecode.
4. Compare a periodic sample with change-aware sampling. Deduplicate near-identical samples within a shot. Retain coverage of static shots and record each sample's interval.
5. Batch work with bounded queues. Commit completed batches under a unique key containing asset version, pipeline revision, stream and timestamp. Publish rows to search only after their vectors are durable. Reconcile orphan writes on restart. Checkpoint by time and resume from a preceding keyframe.
6. Pin model revision, preprocessing, sample policy, dimensions and normalization. A model change creates its own index generation. Switch only after validation. Changing query language does not reindex the library.
7. Keep representative previews within a user-defined budget. If a volume is absent, preserve results and label previews that are unavailable. Reconnect by volume ID and verify the source version before opening it. Removing a root also removes its derived records and cached previews after confirmation.

## Media and search channels

Store the source type (`image`, `video`, `audio`) separately from the search channel (`visual`, `sound`, `speech`, `ocr`). A video can produce several kinds of hits under one asset ID. The Sound Effects filter selects the sound channel and can be narrowed to standalone audio.

- **Images** — apply EXIF orientation, index the full still with the visual encoder and retain its dimensions. Open at full resolution. Omit time fields for stills.
- **Videos** — index sampled frames and process available audio streams independently. Retain stream IDs and map sound hits to the same playback timeline. Silent videos remain visually searchable.
- **Sound effects (SFX)** — decode short effects as whole items and long recordings in overlapping windows. Include brief transients and the last partial window. Keep original duration, channel count and sample rate. Map hits back to unpadded source intervals and merge adjacent matches. Cache compact waveform peaks and play audio only on request. Speech detection must never gate SFX indexing.

## Retrieval

| Intent | Candidate generation | Final check |
|---|---|---|
| Find a still by description or crop | Visual embeddings for photos and reference images | Open the source and highlight the matching crop when verified |
| Find sound by description or example | Compare text or audio against sound embeddings from the same model | Audition the file or jump to the matching interval in a recording or video |
| Describe a scene | Text and image encoders from the same SigLIP2 checkpoint | Merge nearby frames and diversify across shots |
| Find a source from a screenshot | Image embedding plus a perceptual fingerprint baseline | Decode nearby frames and align RGB patches at multiple scales. Compare with SIFT and RANSAC for more complex geometry |
| Find exact text | Filename and later transcript/OCR via FTS5 | Check the original text, retain diacritics and show the excerpt |
| Find a line in another language | Multilingual text embeddings of timed speech and OCR segments | Show the original words, language and interval |

Apply folder, date, media type and resolution constraints before ranking. Preserve quoted strings, filenames, names and time ranges. Compare native queries, English translations and reciprocal rank fusion. Merge channels by rank after grouping by asset and time. Never compare raw E5 and SigLIP scores directly.

Visual similarity alone does not prove provenance. Mark repeated shots, multiple identical copies and feature-poor scenes as ambiguous when the evidence cannot distinguish them. If a drive is offline, skip any verification that requires uncached frames.

## Language and model experiments

- Visual baseline — [SigLIP2 Base](https://huggingface.co/google/siglip2-base-patch16-224). Compare direct Vietnamese, English and translated queries on the same vectors. Evaluate [multilingual OpenCLIP](https://huggingface.co/laion/CLIP-ViT-B-32-xlm-roberta-base-laion5B-s13B-b90k) on a separate index if the baseline falls short. Test INT8 against FP32 before changing defaults.
- Sound — benchmark [CLAP](https://github.com/LAION-AI/CLAP) as a candidate for text-to-sound and sound-to-sound retrieval. Test translated Vietnamese queries against English controls. Check CPU runtime compatibility and weight licensing before selection. Keep sound vectors separate from visual and speech vectors.
- Speech and OCR — retain source text, timestamps and language hints. Evaluate [Whisper](https://github.com/openai/whisper), [PaddleOCR](https://www.paddleocr.ai/latest/en/version3.x/algorithm/PP-OCRv5/PP-OCRv5_multi_languages.html) and [multilingual E5 Small](https://huggingface.co/intfloat/multilingual-e5-small) as opt-in packs. Use separate text and visual vector spaces.
- No required cloud translation. Version the query translator separately. Preserve the original query. Hide language claims until the corresponding pairs have been tested.

## Proposed MCP contract

Start with local stdio and read-only operations. All clients use the same search implementation. Limit access to explicitly shared libraries. Resolve IDs within those roots, including after symlink or junction resolution. A cloud-connected client may forward returned content. Default to metadata and request previews explicitly.

| Tool | Inputs | Returns |
|---|---|---|
| `origin_search` | query, source type, search channel, filters, limit | Ranked assets, optional intervals, match kind and availability |
| `origin_search_by_image` | bounded reference image, mode, limit | Stills or video frames, verification status and evidence |
| `origin_search_by_audio` | bounded reference audio, filters, limit | Similar SFX, source IDs, stream IDs and playback offsets |
| `origin_get_media` | asset ID | Display name, volume, stream metadata and duration |
| `origin_get_preview` | asset ID, preview kind, optional stream and position | Thumbnail, frame, waveform or bounded audio excerpt, or explicit offline/unavailable status |
| `origin_index_status` | optional library ID | Counts for ready, queued, failed and offline items |

Example result shape for an illustrative candidate:

```json
{"asset_id":"a42","drive_label":"Shoot B","start_ms":8200,"end_ms":9400,"match_kind":"visual","verification":"candidate","online":true}
```

Intervals are half-open playback offsets. Raw scores are model-specific. Do not report a probability unless calibrated. Clip export, moving files and deletion are outside the alpha MCP scope.
