"""CPU experiment for the Kenney SFX corpus. Keep model packs and results outside Git."""
import argparse
import csv
import hashlib
import json
import math
import subprocess
import time
import wave
from pathlib import Path

import numpy as np
import onnxruntime as ort
from scipy.signal import resample_poly
from tokenizers import Tokenizer

RATE = 48000


def session(path):
    opts = ort.SessionOptions()
    opts.intra_op_num_threads = 2
    opts.inter_op_num_threads = 1
    return ort.InferenceSession(str(path), opts, providers=["CPUExecutionProvider"])


def unit(output):
    v = output[0]
    norm = np.linalg.norm(v)
    if v.shape != (512,) or not np.isfinite(norm) or norm == 0:
        raise ValueError("invalid CLAP embedding")
    return v / norm


def resample(pcm, src, dst):
    if src == dst:
        return pcm
    factor = math.gcd(src, dst)
    return resample_poly(pcm, dst // factor, src // factor).astype(np.float32)


def read_wav(path):
    with wave.open(str(path), "rb") as f:
        if f.getsampwidth() != 2:
            raise ValueError("expected a PCM16 WAV")
        pcm = np.frombuffer(f.readframes(f.getnframes()), "<i2").astype(np.float32)
        mono = pcm.reshape(-1, f.getnchannels()).mean(axis=1) / 32768
        return resample(mono, f.getframerate(), RATE)


class Audio:
    def __init__(self, root):
        from transformers.audio_utils import mel_filter_bank, window_function
        self.filters = mel_filter_bank(513, 64, 50, 14000, RATE, norm="slaney", mel_scale="slaney")
        self.window = window_function(1024, "hann")
        self.model = session(root / "onnx/audio_model.onnx")

    def __call__(self, samples):
        if not 0 < len(samples) <= 10 * RATE or not np.any(samples):
            raise ValueError("expected up to ten seconds of non-silent audio")
        from transformers.audio_utils import spectrogram
        # The unfused checkpoint repeats whole clips and pads the remaining tail.
        repeated = np.tile(samples, (10 * RATE) // len(samples))
        pcm = np.pad(repeated, (0, 10 * RATE - len(repeated)))
        mel = spectrogram(pcm, self.window, frame_length=1024, hop_length=480, power=2.0,
                          mel_filters=self.filters, log_mel="dB")
        x = mel.T[None, None].astype(np.float32)
        return unit(self.model.run(["audio_embeds"], {"input_features": x})[0])


class Text:
    def __init__(self, root):
        self.tokenizer = Tokenizer.from_file(str(root / "tokenizer.json"))
        self.model = session(root / "onnx/text_model.onnx")

    def __call__(self, prompt):
        ids = self.tokenizer.encode(prompt).ids
        return unit(self.model.run(["text_embeds"], {"input_ids": np.array([ids], dtype=np.int64)})[0])


def gallery(root, models, out):
    paths = []
    seen = set()
    digests = []
    for p in sorted(root.rglob("*.wav")):
        digest = hashlib.sha256(p.read_bytes()).hexdigest()
        if digest not in seen:
            paths.append(p.relative_to(root).as_posix())
            digests.append(digest)
            seen.add(digest)
    if not paths:
        raise ValueError("no WAV files found")
    cache = out / "gallery.npz"
    with (models / "clap/onnx/audio_model.onnx").open("rb") as model:
        key = "clap-unfused-v1:" + hashlib.file_digest(model, "sha256").hexdigest()
    if cache.exists():
        with np.load(cache, allow_pickle=False) as data:
            if "model" in data and data["model"].item() == key and data["hashes"].tolist() == digests:
                vectors = data["vectors"]
                if vectors.shape == (len(paths), 512) and np.isfinite(vectors).all():
                    return paths, vectors
    encoder = Audio(models / "clap")
    vectors, durations = [], []
    started = time.perf_counter()
    for name in paths:
        samples = read_wav(root / name)
        vectors.append(encoder(samples))
        durations.append(len(samples) / RATE)
        if len(vectors) % 50 == 0:
            print(len(vectors), "clips", round(time.perf_counter() - started, 2), "s", flush=True)
    wall = time.perf_counter() - started
    matrix = np.stack(vectors)
    np.savez(cache, model=key, hashes=digests, vectors=matrix)
    stats = dict(count=len(paths), seconds=sum(durations), subsecond=sum(x < 1 for x in durations),
                 wall_seconds=wall, bytes=matrix.nbytes)
    (out / "index.json").write_text(json.dumps(stats, indent=2))
    print(stats, flush=True)
    return paths, matrix


class Translator:
    """Pinned OPUS-MT export with native SentencePiece and greedy decoding."""
    def __init__(self, root):
        import sentencepiece as spm
        self.src = spm.SentencePieceProcessor(model_file=str(root / "source.spm"))
        self.tgt = spm.SentencePieceProcessor(model_file=str(root / "target.spm"))
        self.vocab = json.loads((root / "vocab.json").read_text(encoding="utf8"))
        self.pieces = {i: p for p, i in self.vocab.items()}
        self.config = json.loads((root / "config.json").read_text())
        self.encoder = session(root / "onnx/encoder_model_quantized.onnx")
        self.decoder = session(root / "onnx/decoder_model_quantized.onnx")

    def __call__(self, text):
        pieces = self.src.encode(text, out_type=str)
        ids = [self.vocab.get(p, self.vocab["<unk>"]) for p in pieces]
        eos = self.config["eos_token_id"]
        x = np.array([ids + [eos]], dtype=np.int64)
        mask = np.ones_like(x)
        state = self.encoder.run(None, {"input_ids": x, "attention_mask": mask})[0]
        target = [self.config["decoder_start_token_id"]]
        for _ in range(32):
            inputs = {"input_ids": np.array([target], dtype=np.int64),
                      "encoder_attention_mask": mask, "encoder_hidden_states": state}
            logits = self.decoder.run(["logits"], inputs)[0][0, -1]
            logits[self.config["pad_token_id"]] = -np.inf
            token = int(np.argmax(logits))
            if token == eos:
                break
            target.append(token)
        return self.tgt.decode([self.pieces[i] for i in target[1:]])


def queries(paths):
    with Path(__file__).with_name("sound_queries.csv").open(encoding="utf8") as f:
        prompts = list(csv.DictReader(f))
    result = []
    for item in prompts:
        relevant = [i for i, name in enumerate(paths) if name.startswith(item["prefix"])]
        if len(relevant) < 2:
            raise ValueError(f"missing variants of {item['prefix']}")
        result.append((item, relevant))
    return result


def ranked(scores, names, relevant):
    order = np.argsort(-scores, kind="stable").tolist()
    ranks = [k for k, i in enumerate(order, 1) if i in relevant]
    return {"rank": min(ranks), "top5": [names[i] for i in order[:5]],
            "score": round(float(scores[order[0]]), 6)}


def text_test(models, paths, matrix):
    encode = Text(models / "clap")
    translate = Translator(models / "opus-vi-en")
    results = []
    for q, relevant in queries(paths):
        start = time.perf_counter()
        mt = translate(q["vi"])
        latency = time.perf_counter() - start
        row = {**q, "mt": mt, "mt_ms": round(1000 * latency, 2)}
        for key in ("vi", "en", "mt"):
            v = encode(row[key])
            row[key + "_result"] = ranked(matrix @ v, paths, relevant)
        results.append(row)
    return results


def waveform(samples):
    # DC removal and global energy normalization for the first baseline.
    low = resample(samples, RATE, 8000)
    low -= low.mean()
    norm = float(np.linalg.norm(low))
    if not np.isfinite(norm) or norm < 1e-9:
        raise ValueError("expected a non-silent waveform")
    return low / norm


def window_sum(x, width):
    total = np.cumsum(x, dtype=np.float64)
    prefix = np.pad(total, (width, width - 1), constant_values=(0, total[-1]))
    return prefix[width:] - prefix[:-width]


def correlations(query, waves):
    """Compare global normalization with normalization over the aligned excerpt."""
    from scipy.signal import correlate
    q = waveform(query)
    scores = []
    for x in waves:
        corr = correlate(x, q, mode="full", method="fft")
        # Match every lag with implicit silence beyond the ends of the source.
        local = window_sum(x * x, len(q))
        normalized = corr / np.sqrt(np.maximum(local, 1e-6))
        # The query is zero-mean, so centering each window only changes the denominator.
        variation = local - window_sum(x, len(q)) ** 2 / len(q)
        centered = corr / np.sqrt(np.maximum(variation, 1e-6))
        scores.append((np.max(corr), np.max(normalized), np.max(centered)))
    return np.array(scores).T


def degrade(x, rng):
    crop = x[len(x) // 10:9 * len(x) // 10] * 0.5
    low = resample(resample(crop, RATE, 16000), 16000, RATE)
    noise = rng.normal(0, np.sqrt(np.mean(low ** 2)) / 10, size=len(low))
    return (low + noise).astype("f")


def holdout_test(root, paths, examples, matrix, encode):
    """Additional exact-file probes, excluding all primary query sources."""
    waves = [waveform(read_wav(root / p)) for p in paths]
    seen = {item["index"] for item in examples}
    pool = [i for i in range(len(paths)) if i not in seen]
    rng = np.random.default_rng(2026)
    results = []
    for source in rng.choice(pool, size=50, replace=False):
        x = read_wav(root / paths[source])
        degraded = degrade(x, rng)
        _, window, centered = correlations(degraded, waves)
        results.append({"source": paths[source], "duration": len(x) / RATE,
                        "original": ranked(matrix @ encode(degraded), paths, [source]),
                        "window_original": ranked(window, paths, [source]),
                        "centered_original": ranked(centered, paths, [source])})
    return results


def audio_test(root, paths, matrix, encode):
    """One deterministic reference per group, with and without the original."""
    waves = [waveform(read_wav(root / p)) for p in paths]
    rng = np.random.default_rng(42)
    results = []
    for q, relevant in queries(paths):
        source = int(rng.choice(relevant))
        x = read_wav(root / paths[source])
        degraded = degrade(x, rng)
        start = time.perf_counter()
        scores = matrix @ encode(degraded)
        elapsed = time.perf_counter() - start
        start = time.perf_counter()
        correlation, sliding, centered = correlations(degraded, waves)
        corr_ms = round((time.perf_counter() - start) * 1000, 2)
        centered_exact = ranked(centered, paths, [source])
        centered[source] = -np.inf
        centered_other = ranked(centered, paths, [i for i in relevant if i != source])
        window = ranked(sliding, paths, [source])
        sliding[source] = -np.inf
        window_other = ranked(sliding, paths, [i for i in relevant if i != source])
        exact = ranked(correlation, paths, [source])
        correlation[source] = -np.inf
        other = ranked(correlation, paths, [i for i in relevant if i != source])
        original = ranked(scores, paths, [source])
        scores[source] = -np.inf
        siblings = ranked(scores, paths, [i for i in relevant if i != source])
        results.append({"prefix": q["prefix"], "source": paths[source], "index": source,
                        "duration": len(x) / RATE, "example_ms": round(1000 * elapsed, 2),
                        "original": original, "siblings": siblings, "wave_original": exact,
                        "wave_siblings": other, "correlation_ms": corr_ms,
                        "window_original": window, "window_siblings": window_other,
                        "centered_original": centered_exact, "centered_siblings": centered_other})
    return results


def video_fixture(root, examples, path):
    """Black frames with independently spaced, isolated AAC sound events."""
    rng = np.random.default_rng(7)
    signal = np.zeros(RATE - RATE // 25, dtype="f")
    truth = {}
    for i in rng.permutation(len(examples)):
        name = examples[i]["source"]
        clip = read_wav(root / name)
        start = len(signal)
        truth[name] = [start, start + len(clip)]
        gap = np.zeros(int(rng.uniform(0.8, 1.8) * RATE), dtype="f")
        signal = np.concatenate((signal, clip * (0.65 / np.max(np.abs(clip))), gap))
    subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-n", "-f", "lavfi", "-i",
                    "color=black:s=320x180:r=10", "-f", "f32le", "-ar", str(RATE), "-ac", "1",
                    "-i", "pipe:0", "-shortest", "-c:v", "mpeg4", "-c:a", "aac", "-b:a", "96k",
                    path], input=signal.astype("<f4").tobytes(), check=True)
    return truth


def segments(pcm):
    """Energy gate in 10 ms bins, joining gaps shorter than 250 ms."""
    frames = pcm[:len(pcm) // 480 * 480].reshape(-1, 480)
    active = np.flatnonzero(np.max(np.abs(frames), axis=1) >= 0.01)
    for group in np.split(active, np.flatnonzero(np.diff(active) > 25) + 1):
        if len(group):
            start, end = group[0] * 480, (group[-1] + 1) * 480
            clip = pcm[start:end]
            peak = int(start + np.argmax(np.abs(clip)))
            yield peak, clip


def video_test(root, out, examples, matrix, encode, texts, text_encoder):
    path = out / "effects.mp4"
    truth = video_fixture(root, examples, path)
    raw = subprocess.check_output(["ffmpeg", "-v", "error", "-i", path, "-map", "0:a:0",
                                   "-ac", "1", "-ar", str(RATE), "-f", "f32le", "pipe:1"])
    events = list(segments(np.frombuffer(raw, "<f4")))
    peaks = [t for t, _ in events]
    times = [round(1000 * t / RATE, 2) for t in peaks]
    embeddings = np.stack([encode(clip) for _, clip in events])
    results = []
    for item, prompts in zip(examples, texts, strict=True):
        name = item["source"]
        start, end = truth[name]
        expected = [i for i, t in enumerate(peaks) if start <= t < end]
        row = {"source": name, "start_ms": round(start / 48, 2), "end_ms": round(end / 48, 2)}
        for key in ("example", "vi", "en", "mt"):
            v = matrix[item["index"]] if key == "example" else text_encoder(prompts[key])
            row[key] = ranked(embeddings @ v, times, expected) if expected else {"rank": None}
        results.append(row)
    print("video", len(events), "segments", sum(x["example"]["rank"] is None for x in results), "missed")
    return results


def summarize(label, rows, field):
    ranks = [row[field]["rank"] or math.inf for row in rows]
    print(label, "top1", sum(x == 1 for x in ranks), "top5", sum(x <= 5 for x in ranks),
          "of", len(rows), flush=True)


def evaluate(root, models, out, paths, matrix):
    texts = text_test(models, paths, matrix)
    for lang in ("vi", "en", "mt"):
        summarize(lang, texts, lang + "_result")
    (out / "text.json").write_text(json.dumps(texts, indent=2, ensure_ascii=False), encoding="utf8")
    audio = Audio(models / "clap")
    examples = audio_test(root, paths, matrix, audio)
    for key in ("original", "siblings", "wave_original", "wave_siblings",
                "window_original", "window_siblings", "centered_original", "centered_siblings"):
        summarize(key, examples, key)
    (out / "examples.json").write_text(json.dumps(examples, indent=2), encoding="utf8")
    video = video_test(root, out, examples, matrix, audio, texts, Text(models / "clap"))
    for key in ("example", "vi", "en", "mt"):
        summarize("video " + key, video, key)
    (out / "video.json").write_text(json.dumps(video, indent=2), encoding="utf8")
    holdout = holdout_test(root, paths, examples, matrix, audio)
    for key in ("original", "window_original", "centered_original"):
        summarize("holdout " + key, holdout, key)
    (out / "holdout.json").write_text(json.dumps(holdout, indent=2), encoding="utf8")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("audio", type=Path)
    parser.add_argument("models", type=Path)
    parser.add_argument("out", type=Path)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--evaluate", action="store_true")
    mode.add_argument("--text", help="CLAP text query, no filename search")
    mode.add_argument("--example", type=Path, help="short PCM16 WAV")
    parser.add_argument("--waveform", action="store_true", help="rank by waveform correlation")
    parser.add_argument("--translate", action="store_true", help="translate Vietnamese text locally")
    args = parser.parse_args()
    if args.waveform and not args.example:
        parser.error("--waveform requires --example")
    if args.translate and not args.text:
        parser.error("--translate requires --text")
    args.out.mkdir(parents=True, exist_ok=True)
    if args.evaluate and (args.out / "effects.mp4").exists():
        parser.error("choose a new output directory for another evaluation")
    paths, matrix = gallery(args.audio, args.models, args.out)
    if args.evaluate:
        evaluate(args.audio, args.models, args.out, paths, matrix)
        return
    if args.example:
        samples = read_wav(args.example)
        if args.waveform:
            _, _, scores = correlations(samples, (waveform(read_wav(args.audio / p)) for p in paths))
        else:
            scores = matrix @ Audio(args.models / "clap")(samples)
    else:
        prompt = args.text
        if args.translate:
            prompt = Translator(args.models / "opus-vi-en")(prompt)
            print("OPUS-MT", prompt)
        scores = matrix @ Text(args.models / "clap")(prompt)
    for i in np.argsort(-scores, kind="stable")[:5]:
        print(f"{scores[i]:.4f}", (args.audio / paths[i]).resolve())


if __name__ == "__main__":
    main()
