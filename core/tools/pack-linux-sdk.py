#!/usr/bin/env python3
"""Build and package relocatable Linux GNU static SDK archives (runtime + dev)."""
import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

ROOT = Path(__file__).resolve().parents[1]
ZIP_DATE = (2026, 12, 31, 0, 0, 0)
TRIPLE_TO_PLATFORM = {
    "x86_64-unknown-linux-gnu": "linux-x86_64-gnu",
    "aarch64-unknown-linux-gnu": "linux-arm64-gnu",
}
PLATFORM_TO_TRIPLE = {v: k for k, v in TRIPLE_TO_PLATFORM.items()}


def package_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    match = re.search(r'^version\s*=\s*"([^"]+)"', text, re.MULTILINE)
    if not match:
        raise RuntimeError("Could not determine package version from Cargo.toml")
    return match.group(1)


def host_triple() -> str:
    out = subprocess.check_output(["rustc", "-vV"], cwd=ROOT, text=True)
    for line in out.splitlines():
        if line.startswith("host: "):
            return line[6:].strip()
    raise RuntimeError("Could not determine rustc host triple")


def readme_text(sdk_id: str, version: str) -> str:
    return (
        f"{sdk_id}\n"
        "RYNT kernel and SDK: MIT License.\n"
        "Documentation and downloads: https://docs.rynt.dev/install/\n"
        "Read LICENSE, LICENSE-MIT and notices/README.md for component terms.\n"
        f"Use scripts/install.py in the matching rynt-{version}-sdk-hosts.zip to\n"
        "verify this archive and install it offline. Use the matching SHA256SUMS.\n"
    )


def reuse_toml(version: str, profile: str) -> str:
    headers = ["include/rynt.h", "include/rynt_wire.h"]
    if profile == "dev":
        headers = [
            "include/rynt.h",
            "include/rynt_dev.h",
            "include/rynt_diagnostics.h",
            "include/rynt_wire.h",
        ]
    header_lines = "\n".join(f'  "{h}",' for h in headers)
    return (
        f"# RYNT SDK {version}. See LICENSE and notices/README.md.\n"
        "# The AAR, when present, bundles MIT-licensed headers and kernel code.\n"
        "version = 1\n\n"
        "[[annotations]]\n"
        "path = [\n"
        f"{header_lines}\n"
        "]\n"
        'SPDX-FileCopyrightText = "The RYNT SDK authors and contributors"\n'
        'SPDX-License-Identifier = "MIT"\n\n'
        "[[annotations]]\n"
        "path = [\n"
        '  "lib/librynt_v1.a",\n'
        "]\n"
        'SPDX-FileCopyrightText = "RYNT Kernel rights holders"\n'
        'SPDX-License-Identifier = "MIT"\n'
    )


def write_deterministic_zip(source_dir: Path, zip_path: Path) -> str:
    files = sorted(
        (p for p in source_dir.rglob("*") if p.is_file()),
        key=lambda p: p.relative_to(source_dir).as_posix(),
    )
    with ZipFile(zip_path, "w", compression=ZIP_DEFLATED, compresslevel=9) as zf:
        for file_path in files:
            rel = file_path.relative_to(source_dir).as_posix()
            info = ZipInfo(filename=rel, date_time=ZIP_DATE)
            info.compress_type = ZIP_DEFLATED
            info.external_attr = 0o100644 << 16
            zf.writestr(info, file_path.read_bytes())
    return hashlib.sha256(zip_path.read_bytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--platform",
        choices=sorted(PLATFORM_TO_TRIPLE),
        help="target SDK platform name (defaults to host Linux GNU platform)",
    )
    parser.add_argument("--target", help="optional Rust target triple passed to build-sdk.py")
    parser.add_argument(
        "--out",
        type=Path,
        default=ROOT / "target/sdk-dist",
        help="output directory for zip archives and SHA256SUMS",
    )
    parser.add_argument(
        "--notices-dir",
        type=Path,
        default=ROOT.parent if (ROOT.parent / "notices").is_dir() else ROOT,
        help="directory containing MIT LICENSE, LICENSE-MIT, and notices/ to bundle",
    )
    parser.add_argument(
        "--no-strip",
        action="store_true",
        help="skip strip --strip-debug on lib/librynt_v1.a",
    )
    args = parser.parse_args()

    version = package_version()
    detected_host = host_triple()
    if args.platform:
        platform = args.platform
        target = args.target or (
            None if PLATFORM_TO_TRIPLE[platform] == detected_host else PLATFORM_TO_TRIPLE[platform]
        )
    else:
        triple = args.target or detected_host
        if triple not in TRIPLE_TO_PLATFORM:
            sys.exit(f"Unsupported Linux GNU target triple: {triple}")
        platform = TRIPLE_TO_PLATFORM[triple]
        target = args.target

    out_dir = args.out.resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    checksums = []

    with tempfile.TemporaryDirectory(prefix="rynt-pack-") as tmp:
        tmp_path = Path(tmp)
        for profile in ("dev", "runtime"):
            sdk_id = f"rynt-{version}-{platform}-{profile}"
            staging = tmp_path / sdk_id
            cmd = [
                sys.executable,
                str(ROOT / "tools/build-sdk.py"),
                "--static-only",
                "--out",
                str(staging),
            ]
            if profile == "runtime":
                cmd.append("--runtime-only")
            if target:
                cmd += ["--target", target]
            subprocess.run(cmd, cwd=ROOT, check=True)

            archive_lib = staging / "lib" / "librynt_v1.a"
            if not args.no_strip and archive_lib.is_file() and shutil.which("strip"):
                subprocess.run(["strip", "--strip-debug", str(archive_lib)], check=True)

            (staging / "SDK-ID").write_text(sdk_id + "\n", encoding="ascii")
            (staging / "README.txt").write_text(readme_text(sdk_id, version), encoding="utf-8")
            (staging / "REUSE.toml").write_text(reuse_toml(version, profile), encoding="utf-8")

            if args.notices_dir:
                notices_root = args.notices_dir.resolve()
                if not (notices_root / "LICENSE").read_text(encoding="utf-8").startswith("MIT License"):
                    sys.exit("Expected the MIT release license")
                for name in ("LICENSE", "LICENSE-MIT"):
                    src = notices_root / name
                    if not src.is_file():
                        sys.exit(f"Missing {src}")
                    shutil.copy2(src, staging / name)
                notices_src = notices_root / "notices"
                if not notices_src.is_dir():
                    sys.exit(f"Missing {notices_src}")
                shutil.copytree(
                    notices_src,
                    staging / "notices",
                    ignore=shutil.ignore_patterns("NDK-*"),
                )

            zip_name = f"{sdk_id}.zip"
            zip_path = out_dir / zip_name
            digest = write_deterministic_zip(staging, zip_path)
            checksums.append((digest, zip_name))
            print(f"{digest}  {zip_path} ({zip_path.stat().st_size} bytes)")

    checksums.sort(key=lambda item: item[1])
    sums_path = out_dir / "SHA256SUMS"
    sums_path.write_text(
        "".join(f"{digest}  {name}\n" for digest, name in checksums),
        encoding="ascii",
    )
    print(f"Wrote {sums_path}")


if __name__ == "__main__":
    main()
