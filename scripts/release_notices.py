"""Collect notices from the locked dependency graph of the two shipped binaries."""
import json
import os
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(*args):
    return subprocess.check_output(
        args, cwd=ROOT, encoding="utf-8", env={**os.environ, "CARGO_TERM_COLOR": "never"}
    ).strip()


def dependencies(target):
    metadata = json.loads(run("cargo", "metadata", "--locked", "--offline",
                              "--format-version", "1", "--filter-platform", target))
    tree = run("cargo", "tree", "--locked", "--offline", "--target", target,
               "-p", "origin-cli", "-p", "origin-desktop", "--edges", "normal",
               "--prefix", "none", "--format", "{p}")
    selected = set(re.findall(r"^([\w-]+) v(\S+)", tree, re.M))
    packages = {(p["name"], p["version"]): p for p in metadata["packages"]}
    if not selected or selected - packages.keys():
        raise ValueError("Could not map the Cargo dependency tree to the lockfile")
    return {k: packages[k] for k in sorted(selected)
            if packages[k]["id"] not in metadata["workspace_members"]}


def read(path):
    return path.read_text(encoding="utf-8-sig").strip()


def notices(stage, target=None):
    version = run("rustc", "-Vv")
    target = target or re.search(r"^host: (.+)$", version, re.M)[1]
    packages = dependencies(target)
    roots = {name: Path(p["manifest_path"]).parent for (name, _), p in packages.items()}
    index = ["Origin core dependency notices", version, "Target: " + target,
             "Runtime dependency graph of origin-desktop and origin-cli.",
             "Identical license texts are printed once and referenced by number.",
             "This software is based in part on the work of the Independent JPEG Group."]
    texts = {}
    for (name, ver), package in packages.items():
        root = Path(package["manifest_path"]).parent
        license_id = package["license"]
        if not license_id:
            raise ValueError(f"Review the license for {name} {ver}")
        entries = []
        for item in sorted(root.iterdir()):
            if not item.name.lower().startswith(("license", "licence", "copying", "copyright",
                                                 "unlicense", "notice", "third-party")):
                continue
            paths = sorted(item.rglob("*")) if item.is_dir() else [item]
            entries.extend(read(path) for path in paths if path.is_file())
        if name.startswith("iced_") and not entries:
            entries.append(read(roots["iced"] / "LICENSE"))
        if name == "iced_core":
            entries.append(read(root / "src/layout/DRUID_LICENSE"))
        if name == "iced_graphics":
            entries.append("Iced-Icons.ttf — Copyright (C) 2020 by original authors @ fontello.com")
        if name == "kamadak-exif":
            lines = read(root / "src/lib.rs").split("//!", 1)[0].splitlines()
            entries.append("\n".join(line.removeprefix("//").strip() for line in lines))
        if name == "jpeg-encoder":
            entries.append(read(root / "src/fdct.rs").split("*/", 1)[0] + "*/")
        if name == "read-fonts" and license_id in ("MIT OR Apache-2.0", "Apache-2.0 OR MIT"):
            # 0.22.7 ships relative path placeholders instead of the license texts.
            entries = [read(ROOT / "LICENSE")]
        if name == "clipboard-win":
            entries.append("clipboard-win by Douman\n" + read(roots["error-code"] / "LICENSE"))
        if name == "winapi-x86_64-pc-windows-gnu":
            entries.append(read(roots["winapi"] / "LICENSE-MIT"))
        if name == "drm-fourcc":
            mit = read(roots["iced"] / "LICENSE")
            entries.append("Copyright Daniel Franklin\n\n" + mit[mit.index("Permission is hereby granted"):])
        if name == "option-ext":
            entries.append(f"Unmodified MPL-2.0 source: https://crates.io/api/v1/crates/{name}/{ver}/download")
        if not entries or not any(len(entry) > 200 for entry in entries):
            raise ValueError(f"Missing license text for {name} {ver}")
        ids = [str(texts.setdefault(entry, len(texts) + 1)) for entry in entries if entry]
        index.append(f"{name} {ver} | {license_id} | {', '.join(ids)} | https://crates.io/crates/{name}/{ver}")
    index.extend(f"\n===== {i} =====\n{entry}\n" for entry, i in texts.items())
    licenses = stage / "DEPENDENCIES.txt"
    licenses.write_text("\n".join(index) + "\n", encoding="utf-8")
    rust = Path(run("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
    print(f"Collected notices for {len(packages)} Rust packages on {target}")
    return {"DEPENDENCIES.txt": licenses, "RUST-COPYRIGHT.html": rust}
