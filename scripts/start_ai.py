"""Start the packaged Origin desktop or CLI using the current Python environment."""
import argparse
from importlib import metadata
import os
from pathlib import Path
import shutil
import subprocess


def runtime(folder, windows, env):
    name = "onnxruntime.dll" if windows else "libonnxruntime.so"
    local = folder / name
    if local.is_file():
        return local
    if env.get("ORT_DYLIB_PATH"):
        path = Path(env["ORT_DYLIB_PATH"])
        if path.is_absolute() and path.is_file():
            return path
        raise ValueError("ORT_DYLIB_PATH must point to an existing absolute library path.")
    try:
        package = metadata.distribution("onnxruntime")
    except metadata.PackageNotFoundError:
        pass
    else:
        capi = Path(package.locate_file("onnxruntime/capi"))
        path = capi / (name if windows else f"{name}.{package.version}")
        if path.is_file():
            return path.resolve()
    raise ValueError("In this Python environment run: python -m pip install onnxruntime==1.23.2")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="show runtime and media tool paths")
    mode.add_argument("--cli", nargs=argparse.REMAINDER, help="pass remaining arguments to the CLI")
    args = parser.parse_args()
    folder = Path(__file__).resolve().parent
    windows = os.name == "nt"
    env = os.environ.copy()
    try:
        library = runtime(folder, windows, env)
    except (ValueError, OSError) as exc:
        parser.exit(1, f"{exc}\n")
    env["ORT_DYLIB_PATH"] = str(library)
    if args.check:
        print("ONNX Runtime:", library)
        for tool in ("ffmpeg", "ffprobe"):
            print(tool, shutil.which(tool) or "missing from PATH")
        return 0
    if args.cli is None:
        binary = "Origin.exe" if windows else "Origin"
    else:
        binary = "origin-cli.exe" if windows else "origin"
    program = folder / binary
    if not program.is_file():
        parser.exit(1, f"Extract the Origin archive first. Missing {program}\n")
    return subprocess.call([str(program), *(args.cli or [])], env=env)


if __name__ == "__main__":
    raise SystemExit(main())
