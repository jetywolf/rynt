#!/usr/bin/env python3
"""Run the packaged API on one explicitly selected Android test device."""
import argparse
import filecmp
from pathlib import Path
import subprocess
import tempfile
import zipfile

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("serial")
parser.add_argument("--adb", default="adb")
parser.add_argument("--sdk", type=Path, default=root / "target/mobile/android")
parser.add_argument("--out", type=Path, required=True, help="new local exchange folder")
args = parser.parse_args()
adb = [args.adb, "-s", args.serial]


def shell(*args):
    return subprocess.check_output(adb + ["shell", *args], text=True, timeout=60).strip()


def push(src, name):
    subprocess.run([*adb, "push", str(src), base + "/" + name], check=True, timeout=60)


abi = shell("getprop", "ro.product.cpu.abi")
if abi not in ["arm64-v8a", "x86_64"] or shell("getprop", "sys.boot_completed") != "1":
    raise SystemExit("unsupported ABI or device still booting")
print(abi, "API", shell("getprop", "ro.build.version.sdk"))
args.out.mkdir(parents=True)
base = shell("mktemp", "-d", "/data/local/tmp/rynt.XXXXXXXX")
if not base.startswith("/data/local/tmp/rynt.") or not base.split(".")[-1].isalnum():
    raise SystemExit("invalid temporary path")
shell("mkdir", base + "/exchange")
push(root / "tests/fixtures/m15", "fixtures")
with tempfile.TemporaryDirectory() as tmp:
    for mode, names in [("dev", ["c-host", "cpp-host"]), ("runtime", ["continuation"])]:
        local = args.sdk / mode
        lib = Path(tmp) / "librynt_v1.so"
        with zipfile.ZipFile(local / "rynt.aar") as z:
            lib.write_bytes(z.read("jni/" + abi + "/" + lib.name))
        shell("mkdir", base + "/" + mode)
        push(lib, mode + "/" + lib.name)
        for name in names:
            push(local / abi / name, name)
            shell("chmod", "755", base + "/" + name)
            params = {"c-host": "exchange", "cpp-host": "", "continuation": "fixtures"}
            print(shell("cd", base, "&&", "LD_LIBRARY_PATH=" + base + "/" + mode, "./" + name, params[name]))
for name in ("archive", "packet", "pending", "after"):
    subprocess.run(adb + ["pull", base + "/exchange/" + name, str(args.out / name)], check=True, timeout=60)
    if not filecmp.cmp(args.out / name, root / "tests/fixtures/m15-c" / name, shallow=False):
        raise SystemExit("Android exchange mismatch: " + name)
print("Android archive/program/snapshots match native C")
