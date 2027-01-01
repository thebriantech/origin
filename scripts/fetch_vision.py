"""Opt-in download of pinned Origin models. Python 3.10+, no third-party dependencies."""
import argparse
import hashlib
import shutil
import tempfile
import urllib.request
from pathlib import Path


PACKS = {"vision": "siglip2", "sound": "clap", "language": "multilingual"}

REVISIONS = {
    "clap": "Xenova/clap-htsat-unfused/resolve/c28f2883575e590e04d3146ff0713c2448d691ba",
    "siglip2": "onnx-community/siglip2-base-patch16-224-ONNX/resolve/dedd1e35000301332db9d8d769b3c0f9d5af72ad",
    "clip": "Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523",
    "multilingual": "sentence-transformers/clip-ViT-B-32-multilingual-v1/resolve/58edf8cada9e398793dca955574a48cbb7f18be2",
}

SHA256 = {
    "clap/tokenizer.json": "dc239041d98de27ffc3975473a1a23e3db4c937b23c138c38bbc66588bd247e5",
    "clap/onnx/audio_model.onnx": "a1c2b43c44f71e0fa841a4b86700886c199bf87699ea45632c4d831bc6c88957",
    "clap/onnx/text_model.onnx": "6df7c51f2d78e236a03f2b816e613d538c815639d13644fe7c2124f439da9648",
    "clip/preprocessor_config.json": "6f638fb9401a6d6296feff533ee7efe657b787c49f954f82f5906b36ef2a1b1f",
    "clip/tokenizer.json": "f7f3b7af117d467b58374797691a6438d3e6b9e9cef800dfd5dced7f697a90cd",
    "clip/onnx/text_model_quantized.onnx": "73baab855d406190da9faa498cfedf65f15cf309f4cc7385b7b032e6d08e5c3a",
    "clip/onnx/vision_model_quantized.onnx": "583fd1110a514667812fee7d684952aaf82a99b959760c8d7dca7e0ab9839299",
    "multilingual/tokenizer.json": "5b4e1a8171c81dfd666ae40265b9530c6e0b3d53923fe8ac493dcc84229adf81",
    "multilingual/2_Dense/model.safetensors": "d12568dc7300970a4d3dbb49068ad16cd89b99840b74b026f8e48071e9414f74",
    "multilingual/onnx/model_quint8_avx2.onnx": "fbc8fbeaa5237d96bd1bf430057c70d34de8334a463e933a5faa305f6caeed9c",
    "siglip2/preprocessor_config.json": "9b36b57ebaf20f09bf4c22100ccc21877ea6bfe5aead0c00c59f8af8ccefacfc",
    "siglip2/tokenizer.json": "cb9140fae3ac5122c972d37adf83e1248471a38147ad76f8215c8872c6fd8322",
    "siglip2/onnx/text_model_quantized.onnx": "3a0603d3a00c05a80a6ded4743c16aaac7b1e62cdcc7e362e7ce418659b96400",
    "siglip2/onnx/vision_model_quantized.onnx": "5f2b401c1a4fc095702a5d45348e17ad46c4f87064085365b43c6e8eaa5c0070",
}


def verify(path, expected):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        raise ValueError(f"SHA-256 mismatch for {path}. Choose a new directory or inspect this file.")


def fetch(directory, benchmark=False, *, models=("vision",), check=False):
    selected = {PACKS[key] for key in models}
    if benchmark:
        selected.update(("siglip2", "clip", "multilingual"))
    errors = []
    for name, checksum in SHA256.items():
        model, file = name.split("/", 1)
        if model not in selected:
            continue
        dest = directory / name
        if check or dest.exists():
            try:
                verify(dest, checksum)
                print("Verified", dest)
            except (ValueError, OSError) as exc:
                if not check:
                    raise
                errors.append(str(exc))
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        url = f"https://huggingface.co/{REVISIONS[model]}/{file}"
        print("Fetching", url, flush=True)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            partial = Path(tmp) / dest.name
            with urllib.request.urlopen(url, timeout=120) as response, partial.open("xb") as stream:
                shutil.copyfileobj(response, stream, length=1024 * 1024)
            verify(partial, checksum)
            partial.replace(dest)
    if errors:
        raise ValueError("\n".join(errors))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, nargs="?", default=Path("models"))
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--benchmark", action="store_true", help="vision and CLIP comparisons")
    group.add_argument("--models", nargs="+", choices=PACKS, default=["vision"],
                       help="one or more packs (default: vision)")
    parser.add_argument("--check", action="store_true",
                        help="verify selected files offline without creating or downloading anything")
    args = parser.parse_args()
    try:
        fetch(args.directory, args.benchmark, models=args.models, check=args.check)
    except (OSError, ValueError) as exc:
        parser.exit(1, f"Model setup failed: {exc}\n")
