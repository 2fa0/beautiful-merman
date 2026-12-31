"""Package one worker or index all release archives. Run from repository root."""
import hashlib
import json
from pathlib import Path
import sys
import tarfile
import zipfile

PLATFORMS = {
    "aarch64-apple-darwin": ("darwin", "arm64"),
    "x86_64-apple-darwin": ("darwin", "amd64"),
    "x86_64-unknown-linux-gnu": ("linux", "amd64"),
    "aarch64-unknown-linux-gnu": ("linux", "arm64"),
    "x86_64-pc-windows-msvc": ("windows", "amd64"),
}


def archive(target):
    system, arch = PLATFORMS[target]
    suffix = "zip" if system == "windows" else "tar.gz"
    return f"beautiful-merman-worker-{system}-{arch}.{suffix}"


def package(target):
    name = archive(target)
    binary = "beautiful-merman-worker" + (".exe" if name.endswith(".zip") else "")
    files = [Path("target", target, "embedded", binary), Path("LICENSE"),
             Path("docs/embedding.md"), Path("docs/cli.md"), Path("protocol/v1.schema.json")]
    if name.endswith(".zip"):
        with zipfile.ZipFile(name, "w", zipfile.ZIP_DEFLATED) as out:
            for path in files:
                out.write(path, path.name)
    else:
        with tarfile.open(name, "w:gz") as out:
            for path in files:
                out.add(path, path.name)


def index(version):
    root = Path("dist")
    artifacts = []
    for target, (system, arch) in PLATFORMS.items():
        path = root / archive(target)
        artifacts.append(dict(os=system, arch=arch, target=target, file=path.name,
                              bytes=path.stat().st_size,
                              sha256=hashlib.sha256(path.read_bytes()).hexdigest()))
    data = dict(version=version, protocolVersion=1, workers=artifacts)
    (root / "manifest.json").write_text(json.dumps(data, indent=2) + "\n")
    files = sorted([
        *root.glob("bmerman-*"),
        *root.glob("beautiful-merman-worker-*"),
        root / "manifest.json",
    ])
    (root / "SHA256SUMS.txt").write_text("".join(
        f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in files))


if __name__ == "__main__":
    if sys.argv[1] == "index":
        index(sys.argv[2].lstrip("v"))
    else:
        package(sys.argv[1])
