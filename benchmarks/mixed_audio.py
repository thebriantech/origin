"""Measure short sound localization in an existing soundtrack. Use a private output directory."""
import argparse
from collections import Counter, defaultdict
import csv
import json
from pathlib import Path
import subprocess

import numpy as np
from scipy.ndimage import maximum_filter
from scipy.signal import correlate, resample_poly

RATE = 48000
HZ = 8000
HOP = 80


def decode(path, start=0, seconds=10):
    raw = subprocess.check_output([
        "ffmpeg", "-v", "error", "-nostdin", "-ss", str(start), "-i", str(path.resolve()),
        "-map", "0:a:0", "-t", str(seconds), "-ac", "1", "-ar", str(RATE), "-f", "f32le", "-"])
    return np.frombuffer(raw, "<f4")


def down(x):
    return resample_poly(x, 1, RATE // HZ)


def fingerprints(x):
    """Pairs of nearby spectral peaks, quantized in time and frequency."""
    if len(x) < 256:
        return
    frames = np.lib.stride_tricks.sliding_window_view(x, 256)[::HOP]
    mag = np.abs(np.fft.rfft(frames * np.hanning(256)))
    mag[:, :4] = 0
    peaks = maximum_filter(mag, size=(5, 7))
    times, bins = np.where((mag == peaks) & (mag > mag.max(axis=1, keepdims=True) * 0.12))
    for i, (t, f) in enumerate(zip(times, bins)):
        for j in range(i + 1, min(i + 9, len(times))):
            delta = times[j] - t
            if 2 <= delta <= 35:
                yield (f // 2, bins[j] // 2, delta // 2), int(t)


def align(index, q):
    votes = Counter()
    for key, t in fingerprints(q):
        for pos in index.get(key, ()):
            if pos >= t:
                votes[pos - t] += 1
    if not votes:
        return None
    return votes.most_common(1)[0][0] * HOP


def match(track, q):
    q = q.astype(float) - q.mean(dtype=float)
    sums = np.pad(np.cumsum(track, dtype=float), (1, 0))
    power = np.pad(np.cumsum(track.astype(float) ** 2), (1, 0))
    n = len(q)
    var = power[n:] - power[:-n] - (sums[n:] - sums[:-n]) ** 2 / n
    norm = np.sqrt(np.maximum(var, 1e-10)) * np.linalg.norm(q)
    score = correlate(track, q, mode="valid", method="fft") / norm
    pos = int(score.argmax())
    return pos, round(float(score[pos]), 5)


def evaluate(path, signals, truth):
    track = down(decode(path, seconds=90))
    index = defaultdict(list)
    for key, t in fingerprints(track):
        index[key].append(t)
    rows = []
    for name, samples in signals.items():
        q = down(samples)
        expected = truth.get(name)
        row = dict(source=name, expected_ms=expected)
        landmark = align(index, q)
        row["landmark_ms"] = None if landmark is None else landmark / 8
        for key, x, y in (("raw", track, q), ("diff", np.diff(track), np.diff(q))):
            pos, score = match(x, y)
            row[key + "_ms"] = pos / 8
            row[key + "_score"] = score
        rows.append(row)
    for key in ("landmark", "raw", "diff"):
        matched = [r for r in rows if r["expected_ms"] is not None and
                   r[key + "_ms"] is not None and abs(r[key + "_ms"] - r["expected_ms"]) <= 50]
        print(path.name, key, "within 50 ms", len(matched), end=" ")
        if key != "landmark":
            def accepted(r):
                return r[key + "_score"] >= 0.35
            print("accepted correct", sum(map(accepted, matched)),
                  "absent alerts", sum(accepted(r) for r in rows if r["expected_ms"] is None),
                  "wrong times", sum(accepted(r) and r not in matched for r in rows if r["expected_ms"] is not None))
        else:
            print()
    path.with_suffix(".json").write_text(json.dumps(rows, indent=2))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("audio", type=Path)
    p.add_argument("background", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--start", type=float, default=0)
    args = p.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    bed = decode(args.background, args.start, 90)
    if len(bed) != 90 * RATE or np.max(np.abs(bed)) < 0.001:
        p.error("need 90 seconds of non-silent background")
    rng = np.random.default_rng(193)
    signals, truth = {}, {}
    start = RATE
    with Path(__file__).with_name("sound_queries.csv").open(encoding="utf8") as f:
        for row in csv.DictReader(f):
            variants = sorted(args.audio.glob(row["prefix"] + "*.wav"))
            source, other = rng.choice(variants, 2, replace=False)
            for item in (source, other):
                name = item.relative_to(args.audio).as_posix()
                signals[name] = decode(item)
            name = source.relative_to(args.audio).as_posix()
            truth[name] = start / 48
            start += len(signals[name]) + int(rng.uniform(0.65, 1.3) * RATE)
    if start > len(bed) or len(signals) != 60:
        p.error("unexpected sound pack layout or durations")
    for gain in (0, -6, -12):
        mixed = bed.copy()
        for name, time_ms in truth.items():
            x = signals[name]
            offset = round(time_ms * 48)
            span = mixed[offset:offset + len(x)]
            peak = max(0.03, float(np.max(np.abs(span))))
            span += x * (peak * 10 ** (gain / 20) / np.max(np.abs(x)))
        mixed *= 0.94 / np.max(np.abs(mixed))
        path = args.out / f"mix{gain}.mp4"
        subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-n", "-f", "f32le", "-ar", str(RATE),
                        "-ac", "1", "-i", "pipe:0", "-ss", str(args.start), "-i", args.background,
                        "-map", "1:v:0", "-map", "0:a:0", "-map_metadata", "-1", "-t", "90",
                        "-vf", "scale=480:-2,fps=10", "-c:v", "libx264", "-preset", "ultrafast",
                        "-threads", "2", "-c:a", "aac", "-b:a", "128k", path],
                       input=mixed.astype("<f4").tobytes(), check=True)
        evaluate(path, signals, truth)


if __name__ == "__main__":
    main()
