# Short sound retrieval experiment

O-09 is a standalone CPU benchmark in [Python](../benchmarks/sound.py). The Rust CLI can catalog audio files. The experimental Rust command `origin locate-sound reference.wav track.mp4` uses first differences and normalized correlation, scanning the first audio stream in overlapping blocks. It returns at most one candidate with a score of at least 0.35. The native CLAP index accepts the pinned unfused ONNX export from the reproduction instructions. After metadata indexing, run `origin index-sounds FOLDER --db library.db --model-dir models/clap`. Add `--videos` to also process video tracks. Use `origin search-sounds --db library.db --model-dir models/clap --text "click"` or replace the text option with `--audio click.wav`. Each non-silent ten-second window is indexed independently. Query audio uses the first ten seconds. The timestamps are window starts. Ranking keeps the best window per distinct file digest. The location count includes indexed copies and file browsing retains every location. For examples lasting 20 ms to 10 seconds, the CLI and desktop check up to four available candidates between 1 and 120 seconds long by waveform. A correlation of 0.55 or higher replaces the window start with an estimated offset and sets `correlation`. This heuristic preserves semantic rank and can still miss or misidentify an effect. Use `locate-sound` to check one track independently. The benchmark below is for the Python prototype.

For the native desktop, run `python fetch_vision.py . --models sound` in the extracted core directory and configure [ONNX Runtime and FFmpeg](BUILDS.md). For CLI development from the repository root, run `python scripts/fetch_vision.py models --models sound`. The Python benchmark below has its own dependencies.

## Results

Each cell counts queries with at least one correct answer at rank 1 or within the first five. The primary set has 30 prompts and 30 matching source files. No transcription, visual features or filename scores enter the ranking.

| Description | WAV top 1 | WAV top 5 | Video top 1 | Video top 5 |
| --- | ---: | ---: | ---: | ---: |
| Vietnamese | 0 | 2 | 2 | 4 |
| Vietnamese via OPUS-MT | 8 | 13 | 6 | 16 |
| Handwritten English | 11 | 15 | 8 | 19 |

Translation helped on this set. For example, *tiếng lật trang sách* moved from rank 320 to 1. *Tiếng kẽo kẹt* became *Mash voice* and fell from 27 to 271. Preserve the original query and test domain vocabulary before making translation the default.

| Degraded example | Original top 1 | Original top 5 | Another variant top 1 | Another variant top 5 |
| --- | ---: | ---: | ---: | ---: |
| CLAP | 11 | 18 | 10 | 18 |
| Whole-file correlation | 23 | 23 | 4 | 9 |
| Window energy normalization | 27 | 28 | 8 | 13 |
| Window mean and energy normalization | 30 | 30 | 10 | 14 |

For the variant columns the original is removed. Of the 25 primary source files shorter than one second, CLAP found 13 originals in five results and window energy normalization found 23. Both found all five longer originals. Centering each window recovered all 25 short and all five longer originals at rank 1. The two misses with window energy normalization were footsteps on concrete and wood. Cropping left roughly 2.2% and 0.9% of their mono signal energy. We added per-window mean subtraction after inspecting these queries.

We then sampled 50 other source files without replacement from the same gallery (seed 2026) and applied the same transformation. Both window methods found 50/50 originals at rank 1. CLAP found 13/50 at rank 1 and 24/50 in the first five. This checks different source files under the same distortions. It does not establish that subtracting the window mean helps on other collections.

A separate test used the **clean** originals as CLAP queries against 30 segments of a synthetic AAC track. All 30 events were detected. The highest-ranked timestamp fell inside the correct event for 27 queries and one of the first five did for 28. The text columns above use the same 30 candidates. Their scores cannot be compared directly to retrieval over 352 files.

## Method and limits

- The four Kenney packs supply 354 PCM16 WAVs, 352 unique by file SHA-256, 304.69 seconds in total. 302 unique files are shorter than a second. The [query list](../benchmarks/sound_queries.csv) uses relative path prefixes for group labels and for choosing examples. Other groups can still sound relevant. No listening panel rated them.
- Decode to mono at 48 kHz. For [CLAP](https://huggingface.co/laion/clap-htsat-unfused), repeat complete clips and pad to ten seconds, then compute 64 Slaney mel bands. Search unit-length 512-dimensional float32 embeddings by exhaustive dot product.
- Use one source per group with NumPy seed 42. Keep the middle 80%, halve amplitude, resample through 16 kHz and add white noise at a nominal 20 dB signal-to-noise ratio. Compare exact file identity and same-group retrieval separately. The waveform baselines correlate at 8 kHz over every lag with zero padding. Each uses the same zero-mean, unit-energy query. Normalize the source by total energy, by energy in each aligned window, or by energy after centering each window.
- Use [OPUS-MT](https://huggingface.co/Helsinki-NLP/opus-mt-vi-en) with native SentencePiece, quantized ONNX weights and greedy decoding. English prompts are written independently of the automatic translations.
- Build a black-frame MP4 with 30 isolated sounds in shuffled order, 0.8–1.8 seconds of silence between events and mono AAC at 96 kb/s. Detect 10 ms bins with peak amplitude at least 0.01 and join gaps below 250 ms. Use each segment's peak time for interval scoring. Ground truth is used only for grading.
- Windows x64, Intel Xeon E5-2673 v3, ONNX Runtime CPU, two intra-op threads and one inter-op thread. Two runs produced identical vectors and took 105.3 and 115.3 seconds for decoding, feature extraction and inference after model loading and hashing. Raw vectors occupied 704 KiB, excluding models, metadata and waveform buffers.

In the final run, median query encoding plus dot products took 250 ms for a degraded CLAP example. Computing all three waveform scores together against 352 preloaded waveforms took a median 424 ms. Translation alone took a median 262 ms. These are 30-query observations excluding model startup and file reads.

The [evaluation plan](EVALUATION.md) targets at least 70% top-five example retrieval. CLAP alone fell short on standalone effects. Test waveform verification on a short list from an audio fingerprint index before attempting large archives. Scanning every waveform for each request scales linearly. Keep semantic similarity separate from exact matching. This experiment has no absent-source rejection test, overlapping speech, background music, long ambience, production video edits, GPU or cross-platform measurements.

## Reproduce

Use Python 3.12 in a fresh environment and FFmpeg on PATH (9.1 in this run). Run from the repository root. Install dependencies and fetch the pinned [CLAP export](https://huggingface.co/Xenova/clap-htsat-unfused/tree/c28f2883575e590e04d3146ff0713c2448d691ba) and [translation export](https://huggingface.co/Xenova/opus-mt-vi-en/tree/541dfd72ec07e8f1563795e0224408ad8d729e80) once.

```sh
python -m pip install numpy==2.3.5 scipy==1.16.3 transformers==4.57.3 tokenizers==0.22.2 sentencepiece==0.2.1 onnxruntime==1.23.2 huggingface-hub==0.36.2
python -c "from huggingface_hub import snapshot_download as fetch; fetch('Xenova/clap-htsat-unfused',revision='c28f2883575e590e04d3146ff0713c2448d691ba',allow_patterns=['onnx/audio_model.onnx','onnx/text_model.onnx','tokenizer.json'],local_dir='models/clap')"
python -c "from huggingface_hub import snapshot_download as fetch; fetch('Xenova/opus-mt-vi-en',revision='541dfd72ec07e8f1563795e0224408ad8d729e80',allow_patterns=['config.json','source.spm','target.spm','vocab.json','onnx/encoder_model_quantized.onnx','onnx/decoder_model_quantized.onnx'],local_dir='models/opus-vi-en')"
```

Download Kenney's CC0 [Impact Sounds](https://kenney.nl/assets/impact-sounds), [Interface Sounds](https://kenney.nl/assets/interface-sounds), [RPG Audio](https://kenney.nl/assets/rpg-audio) and [Sci-Fi Sounds](https://kenney.nl/assets/sci-fi-sounds). Extract each pack under `smoke/packs/<slug>/` where the slug is the final part of the URL. Run the following Python code to convert the OGG files directly inside each pack's Audio folder. Keep the original sample rates and channel counts.

```python
from pathlib import Path
import subprocess

for src in Path("smoke/packs").glob("*/Audio/*.ogg"):
    dst = Path("smoke/Audio") / src.parents[1].name / (src.stem + ".wav")
    dst.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-n", "-f", "ogg", "-i", "pipe:0",
                    "-map", "0:a:0", "-map_metadata", "-1", "-c:a", "pcm_s16le", dst],
                   input=src.read_bytes(), check=True)
```

Use a new output folder for each evaluation. Queries reuse its embedding cache. All inference is local.

```sh
python benchmarks/sound.py smoke/Audio models smoke/clap --evaluate
python benchmarks/sound.py smoke/Audio models smoke/clap --text "tiếng lật trang sách" --translate
python benchmarks/sound.py smoke/Audio models smoke/clap --example smoke/Audio/impact-sounds/footstep_grass_000.wav --waveform
```

Omit `--translate` to use CLAP text directly or `--waveform` to use a CLAP audio query. Keep input WAVs non-silent and at most ten seconds. The evaluation writes `index.json`, `gallery.npz`, `text.json`, `examples.json`, `holdout.json`, `video.json` and `effects.mp4` under the output folder. Keep results, media and models outside version control.

## Overlapping soundtrack experiment

Run `python benchmarks/mixed_audio.py smoke/Audio /path/to/video.mp4 smoke/mixed --start 100` with the same Python environment and packs as above. Use a fresh directory. The script creates three 90-second video excerpts with audio, so keep it outside source control. It writes JSON with per-query scores and timestamps next to each MP4.

The test used one local creator video, 30 injected effects (seed 193) and 30 other same-group variants as negative probes. Each effect's peak was scaled relative to the peak of the underlying interval with a floor of 0.03. Each mix was re-encoded to mono AAC at 128 kb/s. Count the best offset as correct within 50 ms, even if the score is low.

| Effect peak vs background | Spectral peak pairs | Waveform | First difference | Correct above 0.35, first difference | Negative probes above 0.35 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0 dB | 11/30 | 19/30 | 24/30 | 20/30 | 8/30 |
| −6 dB | 9/30 | 18/30 | 17/30 | 11/30 | 6/30 |
| −12 dB | 6/30 | 11/30 | 16/30 | 7/30 | 7/30 |

The fingerprint baseline counts offset votes from pairs of local spectral peaks in a 256-sample window at 8 kHz. Very short clips may yield no pairs. The waveform baselines use sliding zero-mean normalized correlation at 8 kHz, with or without first differencing. At a 0.35 cutoff, first differencing also returned an incorrect timestamp for 3, 6 and 5 injected samples respectively. Negative probes were never inserted deliberately, though the underlying soundtrack may contain similar sounds. Treat matches as candidates. This single-background experiment does not measure search across an archive or detection of unknown edited effects.
