# Origin development plan

**Proposed scope · solo developer · Rust desktop · Windows x64 and Ubuntu x64 · CPU baseline**

macOS remains a future target. Builds, testing and packaging for macOS are deferred and do not block the current desktop alpha.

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
| O-07 | Test Iced with wgpu and tiny-skia | Build on Windows x64 and Ubuntu x64. Test the same virtualized gallery and preview in both modes where available. Document unsupported configurations and manual gaps | Independent of O-01 to O-06 |

## Current implementation and remaining checks

Development builds stay on dev. The first public release depends on the exit checks above.

| Area | Available to test | Remaining validation |
|---|---|---|
| Library | [Background queue](DESKTOP.md), incremental scans, pause, resume, cancel, automatic rescan, offline source checks, first-frame previews, metadata filters and removal from the catalog | Disk-full recovery, sustained multi-terabyte use, removable drives and mounted NAS across reconnects |
| Retrieval | [Photo and video search](VISION.md), local refinement, [sound by example or text](SOUND.md), waveform previews, duplicate sound grouping | Hard negatives, edited crops, long clips, precision and recall on a frozen corpus |
| Agent | [Read-only MCP tools](MCP.md) for catalog, previews, timelines and ranked search | Additional clients and cross-platform parity |
| Desktop | [Windows test build](DESKTOP.md), bitmap paste, image viewer, timeline seek and full in-app video and audio playback | [Platform checks](COMPATIBILITY.md), physical audio, GPU and iGPU runtimes, signing and distribution |
| Language | Optional OCR and speech with timestamps, literal matching and multilingual text vectors | Mixed-language recordings, noisy speech, caption sampling and retrieval quality across languages |

Models and personal media stay outside Git. Later work may include clip alignment, reuse detection, edit lists and direct NAS connectors. Mounted folders already use the local filesystem path.

## Decision rules

- If the correct file rarely reaches the candidate list, change sampling or retrieval before tuning geometric verification.
- If top candidates are good but exact matches are unreliable, ship ranked suggestions with timestamps and withhold the verified badge.
- If indexing is slow, profile decode, preprocessing, inference and writes separately. Optimize the measured bottleneck.
- Before public distribution, select the project license, review the distribution terms for every bundled model and binary, document downloads and publish third-party notices. Apache-2.0 is a proposal for original code only.
