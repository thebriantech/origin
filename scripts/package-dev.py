"""Make an x64 archive from a native release build. Never walk a user library."""
import argparse
import hashlib
import platform
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

from release_notices import notices

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = sys.platform == "win32"
MODELS = (
    "siglip2/tokenizer.json", "siglip2/onnx/vision_model_quantized.onnx",
    "siglip2/onnx/text_model_quantized.onnx", "clap/tokenizer.json",
    "clap/onnx/audio_model.onnx", "clap/onnx/text_model.onnx",
    "multilingual/tokenizer.json", "multilingual/2_Dense/model.safetensors",
    "multilingual/onnx/model_quint8_avx2.onnx",
)


def contents(build, pack):
    if WINDOWS:
        files = {"Origin.exe": build / "origin-desktop.exe", "origin-cli.exe": build / "origin.exe"}
    else:
        files = {"origin-desktop": build / "origin-desktop", "origin": build / "origin",
                 "Origin": ROOT / "scripts/origin-linux.sh"}
    files["SETUP.md"] = ROOT / "docs/BUILDS.md"
    files["fetch_vision.py"] = ROOT / "scripts/fetch_vision.py"
    files["start_ai.py"] = ROOT / "scripts/start_ai.py"
    for name in ("LICENSE", "NOTICE", "THIRD_PARTY.md"):
        files[name] = ROOT / name
    if pack:
        runtime = ["ORT-LICENSE", "ORT-ThirdPartyNotices.txt"]
        if WINDOWS:
            runtime.extend(["onnxruntime.dll", "onnxruntime_providers_shared.dll",
                            "libmpv-2.dll", "ffmpeg.exe", "ffprobe.exe", "ffmpeg-LICENSE",
                            "ffmpeg-README.txt"])
            if (pack / "whisper/whisper-cli.exe").is_file():
                runtime.extend(["whisper/whisper-cli.exe", "whisper/ggml-tiny.bin",
                                "whisper/whisper.dll", "whisper/ggml.dll"])
                runtime.extend("whisper/" + f.name for f in sorted((pack / "whisper").glob("ggml-*.dll")))
        else:
            runtime.append("libonnxruntime.so")
        for name in (*MODELS, *runtime):
            files[name] = pack / name
    for name, file in files.items():
        if file.is_symlink() or not file.is_file() or not file.stat().st_size:
            raise ValueError(f"Missing or invalid {name}: {file}")
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build", type=Path, default=ROOT / "target/release")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--private-pack", type=Path, help="Local models and runtime. Keep this build private.")
    args = parser.parse_args()
    if sys.platform not in ("win32", "linux") or platform.machine().lower() not in ("x86_64", "amd64"):
        parser.error("Run on native Windows or Linux x64")
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    system = "windows" if WINDOWS else "linux"
    kind = "private" if args.private_pack else "core"
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    name = f"Origin-v{version}-{system}-x64-{revision[:8]}-{kind}"
    files = contents(args.build, args.private_pack)
    args.out.mkdir(parents=True, exist_ok=True)
    archive = args.out / (name + (".zip" if WINDOWS else ".tar.gz"))
    checksum = archive.with_name(archive.name + ".sha256")
    if archive.exists() or checksum.exists():
        parser.error("Choose a fresh destination")
    with tempfile.TemporaryDirectory(dir=args.out) as work:
        stage = Path(work)
        files.update(notices(stage))
        info = stage / "BUILD.txt"
        info.write_text(f"Origin {version}\nCommit {revision}\n{system} x64 / {kind}\n", encoding="utf-8")
        files["BUILD.txt"] = info
        # On Windows, renaming a ZIP out of a private temp directory keeps
        # the creator-only ACL. Create it next to its destination instead.
        tmp = args.out / (stage.name + ".partial") if WINDOWS else stage / archive.name
        if WINDOWS:
            with zipfile.ZipFile(tmp, "x", zipfile.ZIP_DEFLATED, compresslevel=1) as output:
                for path, source in files.items():
                    output.write(source, name + "/" + path)
        else:
            with tarfile.open(tmp, "x:gz", compresslevel=1) as output:
                for path, source in files.items():
                    entry = output.gettarinfo(str(source), name + "/" + path)
                    entry.uid = entry.gid = 0
                    entry.uname = entry.gname = ""
                    entry.mode = 0o755 if path in ("Origin", "origin", "origin-desktop") else 0o644
                    with source.open("rb") as stream:
                        output.addfile(entry, stream)
        with tmp.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        tmp.rename(archive)
    checksum.write_text(f"{digest}  {archive.name}\n", encoding="ascii", newline="\n")
    print(archive)


if __name__ == "__main__":
    main()
