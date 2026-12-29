# Origin evaluation plan

## Questions for M0

1. Can a cropped or subtitled frame recover the source file and timestamp among similar takes?
2. How much quality does Vietnamese visual search lose relative to English? Does local translation help?
3. What does each hour of footage cost in processing time and disk space on a CPU-only system?
4. Can Origin recover original stills and find sound effects (SFX) without filenames or speech as clues?

## Corpus

### Reproducible smoke test

Run the [quick start](../README.md#run-the-prototype) in a fresh checkout. Only `smoke/gallery` is scanned. The [query manifest](../apps/cli/examples/corpus/queries.jsonl) uses gallery filenames as group IDs and half-open playback intervals in milliseconds. The generator copies it to `smoke/queries.jsonl`. This fixed development set contains synthetic test patterns and noise (seed 42). Keep it separate from any held-out retrieval benchmark.

| File | Check |
| --- | --- |
| 01.mp4 | Variable frame rate and a 5 s container offset. Request 1050 ms and compare the preview with `smoke/queries/frame.png`, extracted independently by frame ordinal. Both should show 1.200 and a blue patch on the left. |
| 02.mov | A 90° display rotation turns 160 × 90 encoded bars into a portrait preview. |
| 03.png | A 200 × 120 test pattern with a fixed crop query. |
| 04.wav | A 250 ms noise burst and a 120 ms reference sample. |

The absent query has no source in the gallery. The text and media queries are inputs for future retrieval tests. The current tests cover metadata, decoding and file handling.

### Real-world evaluation

Begin with a generated smoke fixture for timestamp correctness. For real evaluation, assemble 2–5 hours of authorized footage across at least 30 files. Include handheld B-roll, gameplay with a persistent HUD, interviews, screen recordings, short cuts, low-texture scenes and nearly identical takes. Include H.264, HEVC and variable-frame-rate footage where available. Keep raw clips, index files, previews, transcripts and absolute paths outside Git.

Split by recording session into development and held-out sources **before** creating variants. Use the development partition to set thresholds. Freeze those settings and score the held-out partition once per experiment. Retain the same gallery for all methods being compared. Document source counts, transformations, seed and excluded files.

| Held-out set | First target | Ground truth |
|---|---:|---|
| Still images | 30 photos or graphics with text and crop queries | Source group and crop rectangle where applicable. No time fields |
| Sound effects | 30 paired VI/EN descriptions and 30 reference sounds | Relevant audio files and event intervals in long recordings and videos |
| Screenshot lookup | 30 distinct moments × 4 variants | Source group, source offset and crop rectangle |
| Missing source | 60 queries from outside the gallery | No matching source, including plausible look-alikes |
| Visual descriptions | 30 paired Vietnamese and English intents | Human-reviewed acceptable file/interval pairs |
| Speech and OCR, M4 | 20 intents per direction and channel | VI → EN and EN → VI, plus exact strings and mixed-language clips |

Use original, JPEG recompression, vertical crop and caption overlay variants. Log actual parameters. Avoid sampling only at index timestamps. Repeated shots with indistinguishable origins may have several acceptable intervals. Include duplicate copies in the same source group. Count dependent variants separately by transformation.

Test clicks, impacts, footsteps and long ambience. Hide descriptive filenames. Contrast rain audio over a black frame, silent rain footage, a photo of rain and a voice saying “rain” in a dry room. Only the first should match a sound-only query for rain. Include a sub-second effect near a window boundary with transcription disabled.

Example JSONL records, in milliseconds relative to playback start for timed media:

```jsonl
{"id":"still-01","kind":"image","query":"queries/crop.png","expected":[{"group":"photo-A"}]}
{"id":"sfx-vi","kind":"sound_text","lang":"vi","pair":"rain","query":"tiếng mưa trên mái tôn","expected":[{"group":"rain-wav"},{"group":"rain-video","start_ms":4000,"end_ms":8500}]}
{"id":"sfx-en","kind":"sound_text","lang":"en","pair":"rain","query":"rain on a tin roof","expected":[{"group":"rain-wav"},{"group":"rain-video","start_ms":4000,"end_ms":8500}]}
{"id":"sfx-ref","kind":"sound_example","query":"queries/rain.wav","expected":[{"group":"rain-wav"},{"group":"rain-video","start_ms":4000,"end_ms":8500}]}
{"id":"shot-01","kind":"image","query":"queries/01.jpg","variant":"crop","expected":[{"group":"B","start_ms":8200,"end_ms":9400}]}
{"id":"scene-vi","kind":"visual_text","lang":"vi","pair":"boat","query":"thuyền đánh cá đi qua gầm cầu","expected":[{"group":"B","start_ms":6000,"end_ms":13000}]}
{"id":"scene-en","kind":"visual_text","lang":"en","pair":"boat","query":"a fishing boat passing under a bridge","expected":[{"group":"B","start_ms":6000,"end_ms":13000}]}
{"id":"missing-01","kind":"image","query":"queries/absent.jpg","expected":[]}
```

## Experiment order

1. Measure decode-only throughput and timestamps. Compare 1, 2 and 5 second sampling with scene-aware selection at the same average frame budget.
2. Use one pinned visual encoder and normalized FP32 exact search. Compare initial candidates with dense local refinement and geometric verification. Log whether each miss happened during retrieval or verification.
3. Keep image vectors fixed. Compare native Vietnamese, local Vietnamese-to-English translation, human English controls and fusion. Record the translation engine, original text, output and added latency. Exclude filenames and quoted terms from translation.
4. Only after the baseline, compare inference quantization, vector storage precision and approximate search independently. Track accuracy changes as well as speed. Test with new files arriving during a query.
5. Repeat on a larger real archive before claiming TB-scale throughput. Synthetic vectors may test memory and search latency separately. Label them clearly.

## Proposed gates, not measured results

| Metric | Initial decision threshold |
|---|---|
| Source lookup | Correct source group in top 5 for at least 90% of all positive image queries. Report each variant separately |
| Time accuracy | At least 80% of positive video frame queries have a top-1 result in the correct group within 1 second of the annotated interval. Report median and P95 time error for correct files |
| False verification | Zero verified matches on the initial 60 negatives, with positive verification coverage reported. Require at least 70% correct verified positives to expose a badge in the demo |
| Semantic retrieval | At least 70% of queries in each language return a relevant hit in the first five results per medium. Investigate a gap above 10 percentage points |
| Sound example retrieval | At least 70% return a relevant sound in the first five results. Report short effects, ambience and video tracks separately |
| Search performance | Warm P95 below 1 second for the first ranked candidate list on the stated corpus. Report refinement and preview time separately |
| Reliability | Interrupted indexing resumes without duplicate rows. An unchanged second scan makes no encoder calls. Offline media remain discoverable |

These thresholds are product hypotheses. Zero false matches in 60 negatives still permits a true false-positive rate near 5% at a one-sided 95% confidence bound under independent trials. Expand hard negatives before promoting verified matches publicly.

For whole assets, score the accepted source group. For timed hits, also require a representative timestamp inside an accepted interval. Deduplicate nearby hits from the same shot or sound event before computing top 5. Log at least 100 timed queries after warm-up for alpha latency, plus cold-start results. Report query encoding, retrieval, verification and preview separately.

## Cost reporting

Report stills per second and bytes per image, audio hours indexed per wall-clock hour and waveform cache size. Separate video sound processing costs from frame processing.

Record machine, OS, encoder revision and precision, provider, decoder, codec, resolution, FPS, storage and cache state. Report video-hours processed per wall-clock hour, peak RAM, bytes per source hour and per TB, and a breakdown for vectors, thumbnails, metadata, search structures and models. A TB of compressed footage can contain far more hours than a TB of camera originals.

Reference only — [Jumper](https://docs.getjumper.io/core-concepts/processing) reports 15–20× real time for its fastest visual model on an M1 Pro and about 0.1% of original size for analysis. Do not compare a different machine or disabled features head-to-head.

## Existing exploratory measurement

Windows, Xeon E5-2673 v3, about 32 GB RAM, Python 3.12.16, NumPy 2.3.5. Random FP32 matrix already in RAM, dot product plus unsorted top 20 via argpartition. Three warm-ups and 20 measured queries per shape.

| Shape | Vector bytes | P50 | P95 |
|---|---:|---:|---:|
| 72,000 × 768 | 221,184,000 | 14.9 ms | 17.9 ms |
| 720,000 × 512 | 1,474,560,000 | 100.0 ms | 111.5 ms |
| 720,000 × 768 | 2,211,840,000 | 140.2 ms | 158.0 ms |

This only measures a synthetic in-memory search step. No real media, model inference, disk access, UI or retrieval accuracy was tested. It does not pass any M0 gate.
