"""Install a pinned SDK zip locally. No downloads, hooks, builds or overwrites."""
import hashlib
import io
from pathlib import Path
import re
import stat
import sys
import tempfile
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parent.parent


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def install(path):
    pinned = {name: sha for sha, name in (
        line.split() for line in (ROOT / "SHA256SUMS").read_text().splitlines()
    )}
    match = re.fullmatch(r"rynt-0\.1\.0-([a-z0-9-]+)-(dev|runtime)\.zip", path.name)
    require(match and path.name in pinned, f"Unrecognized SDK file: {path.name}")
    platform, mode = match.groups()
    payload = path.read_bytes()
    require(hashlib.sha256(payload).hexdigest() == pinned[path.name],
            f"SHA-256 mismatch: {path.name}")
    files = {}
    with ZipFile(io.BytesIO(payload)) as archive:
        for item in archive.infolist():
            name = item.filename
            require(not stat.S_ISLNK(item.external_attr >> 16)
                    and name not in files and "\\" not in name and ":" not in name
                    and all(part not in ("", ".", "..") for part in name.split("/")),
                    f"Unsafe SDK entry: {name}")
            files[name] = archive.read(item)
    require(files["SDK-ID"] == (path.stem + "\n").encode("ascii"), "Wrong SDK-ID")
    if platform == "android-arm64-v8a":
        # Gradle consumes the AAR. Cargo links to the same library by filename.
        name = "jni/arm64-v8a/librynt_v1.so"
        with ZipFile(io.BytesIO(files["rynt.aar"])) as aar:
            files[name] = aar.read(name)

    dest = ROOT / "native" / platform / mode
    require(dest == dest.resolve() and not dest.is_symlink(), f"Symlink in {dest}")
    if dest.exists():
        entries = list(dest.rglob("*"))
        require(not any(item.is_symlink() for item in entries)
                and {p.relative_to(dest).as_posix() for p in entries if p.is_file()} == set(files)
                and all((dest / name).read_bytes() == data for name, data in files.items()),
                f"Refusing to overwrite a different installation at {dest}")
    else:
        dest.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
            staging = Path(tmp) / "sdk"
            for name, data in files.items():
                entry = staging / name
                entry.parent.mkdir(parents=True, exist_ok=True)
                entry.write_bytes(data)
            staging.rename(dest)
    print(dest)


if __name__ == "__main__":
    require(len(sys.argv) >= 2, "Usage: python3 scripts/install.py <SDK.zip> [<SDK.zip> ...]")
    for argument in sys.argv[1:]:
        install(Path(argument))
