#!/usr/bin/env python3
"""Exercise the linked XCFramework consumers under an installed Simulator runtime."""
import argparse
import json
from pathlib import Path
import plistlib
import platform
import subprocess
import tempfile

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--sdk", type=Path, default=root / "target/mobile/apple")
parser.add_argument("--arch", choices=["arm64", "x86_64"], default=platform.machine())
args = parser.parse_args()
triple = "aarch64-apple-ios-sim" if args.arch == "arm64" else "x86_64-apple-ios"
for mode in ("runtime", "dev"):
    framework = args.sdk / mode / "Rynt.xcframework"
    libraries = plistlib.loads((framework / "Info.plist").read_bytes())["AvailableLibraries"]
    targets = {(lib.get("SupportedPlatformVariant", "device"), arch)
               for lib in libraries for arch in lib["SupportedArchitectures"] if lib["SupportedPlatform"] == "ios"}
    if targets != {("device", "arm64"), ("simulator", "arm64"), ("simulator", "x86_64")}:
        raise SystemExit("missing slice: " + mode)
devices = json.loads(subprocess.check_output(["xcrun", "simctl", "list", "devices", "available", "-j"]))["devices"]
for family in ("iPhone", "iPad"):
    device = next(d for runtime, items in devices.items() if "iOS" in runtime
                  for d in items if family in d.get("deviceTypeIdentifier", ""))
    print(family, triple, flush=True)
    launch = ["xcrun", "simctl", "spawn", "-s", "-a", args.arch, device["udid"]]
    with tempfile.TemporaryDirectory() as folder:
        for mode, name, params in [("dev", "c-host", [folder]), ("dev", "cpp-host", []),
                                   ("runtime", "continuation", [root / "tests/fixtures/m15"])]:
            subprocess.run([*launch, (args.sdk / mode / triple / name).resolve(), *params], check=True)
        for name in ("packet", "archive", "pending", "after"):
            if (Path(folder) / name).read_bytes() != (root / "tests/fixtures/m15-c" / name).read_bytes():
                raise SystemExit("artifact mismatch: " + name)
        print("Native archive, program, both snapshots OK", flush=True)
