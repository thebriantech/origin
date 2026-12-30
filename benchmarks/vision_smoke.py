"""Exercise the release CLI with real model files and a temporary gallery."""
import argparse
import json
import shutil
import subprocess
import tempfile
from pathlib import Path


def prepare(data, gallery):
    gallery.mkdir(parents=True)
    for name in ["coffee", "motorcycle_left", "motorcycle_right", "grass"]:
        shutil.copy(data / f"{name}.png", gallery)
    # Three one-second shots. The middle shot is absent from the stills.
    for i, name in enumerate(["camera", "chelsea", "astronaut"]):
        subprocess.run([
            "ffmpeg", "-v", "error", "-i", str(data / f"{name}.png"),
            "-vf", "scale=512:384,format=rgb24", str(gallery.parent / f"{i}.png")
        ], check=True)
    subprocess.run([
        "ffmpeg", "-v", "error", "-framerate", "1", "-i", str(gallery.parent / "%d.png"),
        "-vf", "scale=512:384,fps=10,format=yuv420p", "-c:v", "libx264",
        "-threads", "2", str(gallery / "shots.mp4")
    ], check=True)
    for name in ["chelsea", "motorcycle_left"]:
        subprocess.run([
            "ffmpeg", "-v", "error", "-i", str(data / f"{name}.png"),
            "-vf", "crop=iw*0.6:ih*0.6", str(gallery.parent / f"{name}-crop.png")
        ], check=True)


def check(exe, gallery):
    with tempfile.TemporaryDirectory() as tmp:
        db = Path(tmp) / "test.db"

        def run(*args):
            out = subprocess.check_output([exe, "--db", db, *args], encoding="utf-8")
            return [json.loads(line) for line in out.splitlines()]

        indexed = run("index", gallery)[0]
        assert indexed["indexed"] == 5
        count = run("sample", gallery, "--interval-ms", "1000", "--cache-mib", "0")[0]["selected"]
        assert count == 3, count
        first, second = run("embed")[0], run("embed")[0]
        print("embed", first, second)
        assert first["encoded"] == second["skipped"] == 7 and second["encoded"] == 0
        for args, name, at in [
            (["--text", "một con mèo vằn"], "shots.mp4", 1000),
            (["--text", "a striped cat"], "shots.mp4", 1000),
            (["--image", gallery.parent / "chelsea-crop.png"], "shots.mp4", 1000),
            (["--text", "một tách cà phê"], "coffee.png", None),
        ]:
            hits = run("search", *args, "--limit", "2")
            print(args[0], [(Path(h["path"]).name, h["at_ms"], h["score"]) for h in hits])
            assert len(hits) == 2 and hits[0]["score"] >= hits[1]["score"]
            assert Path(hits[0]["path"]).name == name and hits[0]["at_ms"] == at
        # A still repeated for a full second cannot identify a unique frame.
        result = run("search", "--image", gallery.parent / "chelsea-crop.png", "--refine", "--limit", "1")[0]
        review = result["refinement"]
        print("refinement", result["at_ms"], review)
        assert Path(result["path"]).name == "shots.mp4" and 1000 <= result["at_ms"] < 2000
        assert review["status"] == "ambiguous" and review["evidence"]["time_ambiguous"]
        assert review["initial_pts_us"] == 1000000
        pair = run("search", "--image", gallery.parent / "motorcycle_left-crop.png", "--limit", "2")
        print("stereo pair", [(Path(h["path"]).name, h["score"]) for h in pair])
        assert {Path(h["path"]).name for h in pair} == {"motorcycle_left.png", "motorcycle_right.png"}


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("exe", type=Path)
    parser.add_argument("gallery", type=Path)
    parser.add_argument("--prepare", type=Path, help="scikit-image 0.25.2 data directory")
    options = parser.parse_args()
    if options.prepare:
        prepare(options.prepare, options.gallery)
    check(options.exe.resolve(), options.gallery.resolve())
