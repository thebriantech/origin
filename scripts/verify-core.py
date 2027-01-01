"""Check archives against a specific revision before publishing them."""
import argparse
import hashlib
import re
import tarfile
import zipfile
from pathlib import Path

COMMON = {"LICENSE", "NOTICE", "THIRD_PARTY.md", "DEPENDENCIES.txt", "RUST-COPYRIGHT.html",
          "BUILD.txt", "SETUP.md", "fetch_vision.py", "start_ai.py"}
BINARIES = {"windows": {"Origin.exe", "origin-cli.exe"},
            "linux": {"Origin", "origin", "origin-desktop"}}


def verify(folder, system, version, revision):
    prefix = f"Origin-v{version}-{system}-x64-{revision[:8]}-core"
    package = folder / (prefix + (".zip" if system == "windows" else ".tar.gz"))
    checksum = folder / (package.name + ".sha256")
    with package.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if checksum.read_text(encoding="ascii") != f"{digest}  {package.name}\n":
        raise ValueError(f"Checksum mismatch for {package.name}")
    binaries = BINARIES[system]
    expected = sorted(prefix + "/" + name for name in COMMON | binaries)
    if system == "windows":
        with zipfile.ZipFile(package) as archive:
            if sorted(archive.namelist()) != expected or archive.testzip():
                raise ValueError("Invalid Windows archive")
            for entry in archive.infolist():
                if not entry.file_size or (entry.external_attr >> 16) & 0o170000 == 0o120000:
                    raise ValueError(entry.filename)
            info = archive.read(prefix + "/BUILD.txt")
    else:
        with tarfile.open(package, "r:gz") as archive:
            if sorted(archive.getnames()) != expected:
                raise ValueError("Invalid Linux archive")
            for entry in archive.getmembers():
                if not entry.isfile() or not entry.size:
                    raise ValueError(entry.name)
                if Path(entry.name).name in binaries and not entry.mode & 0o111:
                    raise ValueError(f"Not executable: {entry.name}")
            info = archive.extractfile(prefix + "/BUILD.txt").read()
    if info.decode("utf-8").splitlines() != [
        f"Origin {version}", f"Commit {revision}", f"{system} x64 / core"
    ]:
        raise ValueError("Build metadata mismatch")
    print(f"Verified {package.name} ({digest})")
    return {package, checksum}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("version")
    parser.add_argument("revision")
    parser.add_argument("--system", choices=BINARIES)
    args = parser.parse_args()
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[a-z0-9]+\.\d+)?", args.version):
        parser.error("Expected a release or prerelease version")
    if not re.fullmatch(r"[a-f0-9]{40}", args.revision):
        parser.error("Expected a full Git commit ID")
    allowed = set()
    for os_name in ([args.system] if args.system else BINARIES):
        allowed.update(verify(args.folder, os_name, args.version, args.revision))
    if any(p.is_symlink() for p in allowed) or set(args.folder.iterdir()) != allowed:
        parser.error("Unexpected entries in the release directory")
