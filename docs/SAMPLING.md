# Video sampling

Origin stores presentation timestamps and JPEG previews for future visual retrieval. The [quick start](../README.md#sample-indexed-videos) uses the existing SQLite catalog.

## Pipeline

FFmpeg decodes the first non-cover video stream in presentation order. It applies rotation, scales to fit 224 × 224, converts to RGB and streams PPM frames. The reader pairs each frame with the corresponding numbered `showinfo` timestamp in microseconds. A mismatch aborts the video. Timestamps are relative to playback start, including for variable-rate clips. There is no seek per sample.

Fixed mode keeps the first available frame on or after each time grid point. A long frame gap never produces copies of the same decoded frame. Adaptive mode processes every frame using a 32 × 24 grid of mean RGB colors.

- Compare the current grid with both the previous frame and the last kept frame. Compute mean change across the grid and the largest change among 2 × 2 cell blocks.
- Compare a 64-bit horizontal difference hash with the last kept hash. Suppress a near match only when both color distances are small. This retains solid-color cuts that have identical hashes.
- Preserve strong cuts immediately. Treat strong local changes as events when the background has settled. Update motion and local baselines with an exponential moving average. The motion interval is 350 ms, otherwise 1 s, subject to near-match suppression. A static shot can therefore have only one sample.

These thresholds are experimental. Slow fades, fast motion, flashing lights and tiny overlays need evaluation on real footage. The sampler reduces downstream work but still decodes the full video.

## Catalog and recovery

The first write upgrades a v1 catalog to v2, preserving asset IDs. Each video has one active policy and source digest. A successful resample replaces that video's sample IDs. A changed source digest invalidates the previous set on reindex. Unchanged videos are skipped. Re-run `index` after filesystem changes and use `index --verify` if changed content may retain the same length and modification time.

The sampler stages each video in a temporary SQLite table and publishes it in one transaction. On interruption, rerun the same command. Completed videos survive and the interrupted video restarts from the beginning. The writer lock serializes sampling with indexing. A bad video is reported and other videos can continue. The process exits with failure if any video failed.

The global FIFO cache budget counts live JPEG payloads across the catalog. It excludes database page overhead, free pages, temporary staging, and WAL files. Eviction keeps timestamps and hashes. SQLite can reuse freed pages without shrinking the file. To refill evicted images, rerun with a larger budget and `--refresh`.

## O-03.2 development benchmark

Run a release build with FFmpeg, ffprobe, Python and psutil installed. The generator requires FFmpeg with libx264. Use the executable path for the current platform.

```sh
cargo build --release --locked
python benchmarks/sampling.py target/release/origin
```

Optional detector comparisons use `--detectors` and the extra packages listed below. These are benchmark dependencies only.

The script generates a 16-second H.264 video, 640 × 360 at 25 fps. The 400 frames include a moving test pattern, three full-frame color changes and two small corner changes. Five short events last 80–240 ms. A hit requires a selected timestamp inside the annotated half-open interval. The motion section has its own non-overlapping reference window. The script chooses a matched fixed interval from duration divided by the adaptive count, rounded up to the next millisecond.

| Method | Frames kept | Short events | All events |
| --- | ---: | ---: | ---: |
| Fixed 1000 ms | 16 | 0/5 | 1/6 |
| Fixed 762 ms | 21 | 2/5 | 3/6 |
| Adaptive v2 | 21 | 5/5 | 6/6 |

Both tested machines produced the counts above at commit `2992a63`. The development clip was used to refine the local-change rule, which reduced selection from 24 to 21 frames. This is a regression case, not a held-out retrieval score. Event placement relative to a fixed grid matters. A frame on the gray background just outside a short interval does not count.

| Platform | Policy | Wall ms | CPU ms | Peak RSS MiB | JPEG bytes |
| --- | --- | ---: | ---: | ---: | ---: |
| Windows x64 | Fixed 1000 ms | 648 | 1047 | 33.16 | 33,730 |
| Windows x64 | Fixed 762 ms | 581 | 859 | 33.14 | 44,127 |
| Windows x64 | Adaptive | 600 | 1047 | 33.17 | 64,974 |
| Ubuntu x86-64 | Fixed 1000 ms | 205 | 290 | 63.93 | 33,624 |
| Ubuntu x86-64 | Fixed 762 ms | 202 | 260 | 64.05 | 44,013 |
| Ubuntu x86-64 | Adaptive | 203 | 290 | 63.89 | 64,783 |

These are medians of three forced refreshes after one warm-up per method. The timer covers sampling and persistence, excluding fixture generation and initial metadata indexing. CPU and memory are approximate process-tree sums from psutil polled every 5 ms. Short-lived activity can be missed and shared pages can be counted twice. Machines and FFmpeg builds differ. The small timing differences are insufficient to claim speed advantages. Adaptive mode spent more JPEG bytes on the moving content.

### Detector comparison

These are raw candidate frames including frame zero, without the Origin interval rules. The detectors serve different purposes and do not have equal output budgets. Compare missed events, not throughput. The optional Windows run used Python 3.12, PySceneDetect 0.6.7.1, OpenCV headless 4.14.0.94, NumPy 2.3.5, PyAV 16.1.0 and psutil 7.2.2.

| Detector or signal | Candidates | Short events |
| --- | ---: | ---: |
| FFmpeg scdet (threshold 10) | 9 | 3/5 |
| PySceneDetect ContentDetector | 7 | 2/5 |
| PySceneDetect AdaptiveDetector | 9 | 3/5 |
| PySceneDetect HashDetector | 9 | 3/5 |
| PySceneDetect HistogramDetector | 9 | 3/5 |
| Adjacent dHash, 8 changed bits | 5 | 1/5 |
| Local grayscale SSIM below 0.92 | 65 | 3/5 |
| Decoder motion vectors, over 10% longer than 1 pixel | 97 | 0/5 |

[PySceneDetect's detector reference](https://www.scenedetect.com/docs/latest/api/detectors.html) describes the HSV, rolling average, perceptual hash and luma histogram methods. We used a one-frame minimum and 224 × 126 images. The [FFmpeg scene change filter](https://ffmpeg.org/ffmpeg-filters.html#scdet) ran at source resolution. The [SSIM comparison](https://ffmpeg.org/ffmpeg-filters.html#ssim) uses a separate OpenCV implementation on adjacent frames. [FFmpeg motion-vector export](https://ffmpeg.org/ffmpeg-codecs.html#Codec-Options) depends on decoder support. The motion heuristic evaluates vectors exported by PyAV, which were present on 395 frames. Motion was a poor proxy for a sudden cut here.

The current selector combines color, locality, motion history and a simple [difference hash](https://github.com/JohannesBuchner/imagehash). Before choosing defaults for large archives, repeat on independent camera footage, screen recordings and hard negatives from the [evaluation plan](EVALUATION.md).
