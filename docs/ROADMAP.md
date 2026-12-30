# Origin development plan

**Proposed scope · solo developer · Rust desktop · Windows, macOS and Linux · CPU baseline**

## Alpha outcome

Images, videos and sound effects (SFX) are first-class library assets. The alpha targets JPEG, PNG and WebP stills, MP4 and MOV clips, and standalone WAV, FLAC and MP3 effects. Report unsupported codecs explicitly. Sound search covers non-speech audio in standalone files and video tracks, independently of M4 transcription.

An editor can index selected folders, paste a reference frame or type a description, inspect ranked matches and jump into the original clip. A local agent can query the same index. The first differentiation to test is reliable source lookup for cropped, compressed or subtitled frames amid similar footage.

Local search, clipboard input, offline drives and MCP already exist in [Jumper](https://getjumper.io/features/visual-search) and [Sift](https://siftclips.com/mcp/). Compare against [FrameScout](https://github.com/bobgsning/FrameScout) for discovery and [SceneSpy](https://github.com/guilhermejaques/scenespy) for frame lookup. Publish only comparisons run on the same inputs. An open, reproducible benchmark is part of the deliverable.

## Milestones

A milestone is complete when its exit check passes. M3 includes packaging, signing and hardware validation for each release target.

| Milestone | Deliverable | Exit check |
|---|---|---|
| M0 · Feasibility | Test stills, clips and sound effects alongside a native UI prototype | Report retrieval quality per medium, false matches and untested platforms |
| M1 · Local engine | Index a mixed folder, resume and search from CLI | Find a still by crop, a clip by frame and a sound by description. Verify restart and drive reconnection without duplicates |
| M2 · Agent access | Read-only MCP over stdio, using M1 | CLI and MCP agree on ranked IDs and applicable intervals for each medium. Unregistered media cannot be read |
| M3 · Desktop alpha | Folder selection, capture, media filters, image viewer, video seeking and SFX waveform playback | Complete all three workflows on packaged builds per the [compatibility matrix](COMPATIBILITY.md). Publish per-platform status and known gaps |
| M4 · Language packs | Optional speech and OCR workers, cross-language text search | English query retrieves a Vietnamese line and vice versa. Exact quoted text stays intact. Enabling either worker leaves visual vectors unchanged |

**Critical path** — M0 → M1 → M2 → M3. Test multilingual visual queries in M0. Speech and on-screen text are separate capabilities and need their own evidence before being advertised.

## Sprint 1 · prove the search loop

The identifiers below are local backlog references. No GitHub issues are required to start.

| ID | Task | Done when | Depends on |
|---|---|---|---|
| O-01 | Build a rights-cleared mixed-media corpus and query manifest | A fixed seed reproduces transformations. Label expected assets, intervals where applicable and missing sources. Freeze the evaluation split | — |
| O-02 | Probe and decode video with FFmpeg | Emit source ID, presentation time and thumbnail. Test variable frame rate, rotation and a file with a nonzero start time | O-01 |
| O-03.1 | Persist local media metadata in SQLite | Skip unchanged files, resume interrupted work, retain offline locations and report byte-identical duplicates | O-01, O-02 |
| O-03.2 | Sample video frames for indexing | Persist sample times and source references. Verify seeks against the VFR fixture | O-03.1 |
| O-03.3–6 | Implement baseline retrieval | Encode sampled frames once. A screenshot, English text and Vietnamese text each return top candidates with timestamps. Record model revision and preprocessing | O-03.2 |
| O-04 | Add verification and time refinement | Compare plain vector retrieval with local feature matching and dense decoding around hits. Return inconclusive on insufficient evidence | O-03.3–6 |
| O-08 | Index still images as sources | Text and cropped references return the original still, thumbnail and dimensions without a timestamp | O-01 |
| O-09 | Test sound retrieval separately from speech | Text and example sounds retrieve standalone SFX and timed sound events in video with transcription disabled | O-01, O-02 |
| O-05 | Measure indexing, search and storage | Run the [evaluation protocol](EVALUATION.md). Save per-query results, failures and machine details. Include the cost of previews | O-03, O-04, O-08, O-09 |
| O-06 | Decide the alpha scope | Record which configuration wins, what failed and whether source verification is ready. Update the architecture decisions | O-05 |
| O-07 | Test Iced with wgpu and tiny-skia | Build on all three desktop OS families. Test the same virtualized gallery and preview in both modes where available. Document unsupported configurations and manual gaps | Independent of O-01 to O-06 |

**Current implementation** — O-01 and O-02 have a synthetic development fixture and a manually checked timestamp. O-03.1 adds a [persistent metadata catalog](../README.md#index-a-folder). O-03.2 adds [adaptive and fixed sampling](SAMPLING.md), cached previews and per-video recovery. O-03.3–6 adds [opt-in CPU embeddings and exact visual ranking](VISION.md). The CLI retrieves a sampled scene by crop and direct Vietnamese and English text on a controlled fixture. O-04 includes [optional image refinement](VISION.md#refine-an-image-match) with local patch matching, nearby frame decoding and explicit ambiguity. Evaluate harder crops, similar takes and missing-source queries before showing a verification badge. O-09 has a [CPU benchmark for short sound effects](SOUND.md). A [Windows desktop MVP](DESKTOP.md) now supports visual search and experimental sound matching on one mixed track. Large libraries, persistent audio fingerprints and other desktop platforms remain open. No personal footage or model weights are included. Real archive throughput and retrieval accuracy remain unmeasured.

## Follow-up backlog

- M1 — distinguish moved, changed, missing and offline assets. Add resumable jobs, a bounded preview cache, exact filename search and metadata filters. Test disk-full recovery.
- M2 — publish schemas for search, status, metadata and preview. Return stable asset IDs, avoid raw filesystem access and cap response sizes.
- M3 — separate similar and verified hits, show why a frame matched, add cancellation and report per-drive indexing progress. Confirm playback opens within the measured tolerance.
- M4 — evaluate OCR sampling on short titles and captions, speech language switches, accented and unaccented names, and mixed-language queries.
- Later — match short clips, map compilations to source intervals, detect reused footage, export edit lists, and support NAS. Defer custom training, cloud sync and editor plugins until the core workflow is validated.

## Decision rules

- If the correct file rarely reaches the candidate list, change sampling or retrieval before tuning geometric verification.
- If top candidates are good but exact matches are unreliable, ship ranked suggestions with timestamps and withhold the verified badge.
- If indexing is slow, profile decode, preprocessing, inference and writes separately. Optimize the measured bottleneck.
- Before public distribution, select the project license, review the distribution terms for every bundled model and binary, document downloads and publish third-party notices. Apache-2.0 is a proposal for original code only.
