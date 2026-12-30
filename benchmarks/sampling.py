"""Reproduce the O-03.2 synthetic smoke benchmark in a fresh temporary directory."""
import argparse
import json
import math
import re
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

# Each event is a distinct visual state, with an exclusive end frame at 25 fps.
EVENTS = [(57, 61), (112, 117), (157, 160), (200, 238), (238, 240), (351, 357)]
FPS = 25
N = 400


def run(*args):
    return subprocess.check_output(args, text=True)


def fixture(folder):
    source = folder / "shots.mp4"
    filters = [
        "[0:v][1:v]overlay=enable='between(n,200,299)'",
        "drawbox=c=blue:t=fill:enable='between(n,57,60)'",
        "drawbox=c=white:t=fill:w=52:h=30:x=20:y=20:enable='between(n,112,116)'",
        "drawbox=c=red:t=fill:enable='between(n,157,159)'",
        "drawbox=c=yellow:t=fill:enable='between(n,238,239)'",
        "drawbox=c=white:t=fill:w=48:h=25:x=530:y=275:enable='between(n,351,356)'",
    ]
    run("ffmpeg", "-v", "error", "-nostdin", "-f", "lavfi", "-i",
        "color=c=gray:s=640x360:r=25:d=16", "-f", "lavfi", "-i",
        "testsrc2=s=640x360:r=25:d=16", "-filter_complex", ",".join(filters),
        "-c:v", "libx264", "-threads", "2", "-preset", "veryfast", "-crf", "17",
        "-g", "250", "-pix_fmt", "yuv420p", source)
    return source


def score(name, indices):
    hits = [any(start <= i < end for i in indices) for start, end in EVENTS]
    short = [h for h, (a, b) in zip(hits, EVENTS) if b - a <= 6]
    print(f"{name:16} {len(indices):3}/{N}  events {sum(hits)}/6  short {sum(short)}/5  "
          + "".join("Y" if x else "-" for x in hits))


def detectors(source):
    # Optional Python-only comparisons. Use one shared sequential decode.
    import av
    import cv2
    import numpy as np
    from scenedetect.detectors import (ContentDetector, AdaptiveDetector,
                                       HashDetector, HistogramDetector)

    tests = {cls.__name__: cls(min_scene_len=1) for cls in
             (ContentDetector, AdaptiveDetector, HashDetector, HistogramDetector)}
    points = {name: {0} for name in [*tests, "dHash", "SSIM", "motion-vectors"]}
    previous = None
    vector_frames = 0
    with av.open(str(source)) as video:
        stream = video.streams.video[0]
        stream.codec_context.options = {"flags2": "+export_mvs"}
        for i, frame in enumerate(video.decode(stream)):
            image = frame.reformat(width=224, height=126, format="bgr24").to_ndarray()
            for name, detector in tests.items():
                points[name].update(detector.process_frame(i, image))
            gray = cv2.cvtColor(image, cv2.COLOR_BGR2GRAY).astype(np.float32)
            tiny = cv2.resize(gray, (9, 8), interpolation=cv2.INTER_AREA)
            bits = tiny[:, 1:] > tiny[:, :-1]
            if previous is not None:
                old, old_bits = previous
                if np.count_nonzero(bits != old_bits) >= 8:
                    points["dHash"].add(i)
                if ssim(gray, old, cv2) < 0.92:
                    points["SSIM"].add(i)
            previous = gray, bits
            vectors = frame.side_data.get("MOTION_VECTORS")
            if vectors is not None:
                vector_frames += 1
                mv = vectors.to_ndarray()
                lengths = np.hypot(mv["motion_x"], mv["motion_y"]) / mv["motion_scale"]
                if np.mean(lengths > 1.0) > 0.1:
                    points["motion-vectors"].add(i)
        assert i + 1 == N and vector_frames > 0
    print("Frames carrying decoder motion vectors:", vector_frames)
    for name, indices in points.items():
        score(name, indices)


def ssim(a, b, cv2):
    def blur(img):
        return cv2.GaussianBlur(img, (11, 11), 1.5)
    x, y = blur(a), blur(b)
    c1, c2 = 2.55**2, 7.65**2
    numerator = (2*x*y+c1) * (2*(blur(a*b)-x*y)+c2)
    denominator = (x*x+y*y+c1) * (blur(a*a)+blur(b*b)-x*x-y*y+c2)
    return (numerator/denominator).mean()


def measured(cmd):
    import psutil

    # Estimate process-tree peak RSS and CPU seconds, including ffmpeg.
    start = time.perf_counter()
    proc = subprocess.Popen(cmd, stdout=subprocess.PIPE, text=True)
    cpu, peak = {}, 0
    while proc.poll() is None:
        rss = 0
        try:
            parent = psutil.Process(proc.pid)
            for p in [parent, *parent.children(recursive=True)]:
                with p.oneshot():
                    clocks = p.cpu_times()
                    cpu[p.pid] = clocks.user + clocks.system
                    rss += p.memory_info().rss
        except (psutil.NoSuchProcess, psutil.AccessDenied):
            pass
        peak = max(peak, rss)
        time.sleep(0.005)
    stdout, _ = proc.communicate()
    assert proc.returncode == 0, stdout
    return (time.perf_counter()-start)*1000, sum(cpu.values())*1000, peak/2**20


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("origin", type=Path)
    parser.add_argument("--detectors", action="store_true")
    args = parser.parse_args()
    exe = args.origin.resolve()
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        media = root / "media"
        media.mkdir()
        video = fixture(media)
        data = run("ffmpeg", "-v", "error", "-i", video, "-vf",
                   "scdet=t=10,metadata=print:key=lavfi.scd.time:file=-",
                   "-an", "-f", "null", "-")
        score("FFmpeg scdet", {0, *map(int, re.findall(r"frame:\s*(\d+)", data))})
        if args.detectors:
            detectors(video)
        # Derive a second baseline from the actual output count, without
        # inspecting which reference events were hit.
        interval = 1000
        for name in ("fixed-1s", "adaptive", "fixed-matched"):
            flags = [] if name == "adaptive" else ["--interval-ms", str(interval)]
            if name == "fixed-matched":
                print("Matched grid interval (ms):", interval)
            db = root / (name + ".db")
            run(exe, "index", media, "--db", db)
            cmd = [exe, "sample", media, "--db", db, *flags]
            assert json.loads(run(*cmd))["decoded"] == N
            runs = [measured([*cmd, "--refresh"]) for _ in range(3)]
            rows = [json.loads(x) for x in run(exe, "samples", "--db", db).splitlines()]
            if name == "adaptive":
                interval = math.ceil(N * 1000 / FPS / len(rows))
            score(name, [r["pts_us"] * FPS // 1_000_000 for r in rows])
            print("Median wall ms, CPU ms, peak MiB:", [round(statistics.median(x), 2)
                                                        for x in zip(*runs)])
            print("Thumbnail bytes:", sum(r["thumbnail_bytes"] for r in rows))


if __name__ == "__main__":
    main()
