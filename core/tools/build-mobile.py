#!/usr/bin/env python3
"""Package the public C boundary and link independent consumers with platform SDKs."""
import argparse
import json
import re
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import zipfile

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
target = parser.add_mutually_exclusive_group(required=True)
target.add_argument("--android", type=Path, metavar="NDK")
target.add_argument("--ohos", type=Path, metavar="NATIVE_SDK")
target.add_argument("--apple", action="store_true")
parser.add_argument("--out", type=Path, default=root / "target/mobile")
args = parser.parse_args()
out = args.out.resolve()
os.environ["CARGO_INCREMENTAL"] = "0"


def run(*cmd, **kwargs):
    print("+", *cmd, flush=True)
    subprocess.run(cmd, cwd=root, check=True, **kwargs)


def sdk(triple, mode, folder, linker=None, flags=()):
    env = dict(os.environ)
    if linker:
        key = "CARGO_TARGET_" + triple.upper().replace("-", "_")
        env[key + "_LINKER"] = str(linker)
        if flags:
            env[key + "_RUSTFLAGS"] = " ".join("-C link-arg=" + f for f in flags)
    run(sys.executable, root / "tools/build-sdk.py", "--target", triple,
        "--native-only" if linker else "--static-only", "--out", folder,
        *([] if mode == "dev" else ["--runtime-only"]), env=env)


def hosts(folder, mode, cc, cxx, flags, link):
    entries = [("main.c", "c-host"), ("main.cpp", "cpp-host")] if mode == "dev" else [
        ("continuation.c", "continuation")]
    for src, exe in entries:
        cpp = src.endswith("cpp")
        run(cxx if cpp else cc, *flags, "-std=c++14" if cpp else "-std=c99", "-Wall",
            "-Wextra", "-Werror", "-I", folder / "include", root / "examples/native" / src,
            *(["-static-libstdc++"] if cpp and not args.apple else []), *link, "-o", folder / exe)


def shared(mode, abi, triple, cc, cxx, flags=()):
    folder = out / ("android" if args.android else "ohos") / mode / abi
    # Keep both ABIs compatible with 4 KiB and 16 KiB Android devices.
    if args.android:
        flags = [*flags, "-Wl,-z,max-page-size=16384", "-Wl,-z,common-page-size=16384"]
    sdk(triple, mode, folder, cc, [*flags, "-Wl,-soname,librynt_v1.so"])
    lib = folder / "lib"
    if not (lib / "librynt_v1.so").is_file():
        raise SystemExit("shared library missing")
    hosts(folder, mode, cc, cxx, flags, ["-L", lib, "-lrynt_v1", "-Wl,-rpath,$ORIGIN/lib"])
    return folder


def android(mode):
    ndk = args.android.resolve()
    host = {"Darwin": "darwin-x86_64", "Linux": "linux-x86_64"}[platform.system()]
    cc = ndk / "toolchains/llvm/prebuilt" / host / "bin"
    targets = [("arm64-v8a", "aarch64-linux-android"), ("x86_64", "x86_64-linux-android")]
    folders = {abi: shared(mode, abi, triple, cc / (triple + "24-clang"),
                           cc / (triple + "24-clang++")) for abi, triple in targets}
    for folder in folders.values():
        headers = subprocess.check_output([cc / "llvm-readelf", "-lW", folder / "lib/librynt_v1.so"], text=True)
        align = [int(line.split()[-1], 16) for line in headers.splitlines() if line.lstrip().startswith("LOAD ")]
        if not align or min(align) < 16384:
            raise SystemExit(f"Android alignment error: {folder} {align}")
        print("ELF LOAD alignment", folder.name, align)
    # Android loads a standard native library. Include both plain JNI packaging
    # and Prefab metadata so CMake consumers can import the headers and .so.
    archive = out / "android" / mode / "rynt.aar"
    revision = re.search(r"Pkg\.Revision\s*=\s*(\d+)", (ndk / "source.properties").read_text())
    if not revision:
        raise SystemExit("missing NDK revision")
    ndk_version = int(revision.group(1))
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("AndroidManifest.xml", '<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.rynt.sdk"><uses-sdk android:minSdkVersion="24"/></manifest>')
        z.writestr("R.txt", "")
        z.writestr("prefab/prefab.json", json.dumps(dict(name="rynt", schema_version=2, dependencies=[])))
        module = "prefab/modules/rynt_v1/"
        z.writestr(module + "module.json", json.dumps(dict(export_libraries=[])))
        for header in sorted((folders["arm64-v8a"] / "include").glob("*.h")):
            z.write(header, module + "include/" + header.name)
        for abi, folder in folders.items():
            lib = folder / "lib/librynt_v1.so"
            prefix = module + "libs/android." + abi + "/"
            z.write(lib, "jni/" + abi + "/" + lib.name)
            z.write(lib, prefix + lib.name)
            z.writestr(prefix + "abi.json", json.dumps(dict(abi=abi, api=24, ndk=ndk_version, stl="none", static=False)))
    with zipfile.ZipFile(archive) as z:
        if z.testzip():
            raise SystemExit("invalid Android archive")
        for abi, folder in folders.items():
            if z.read("jni/" + abi + "/librynt_v1.so") != (folder / "lib/librynt_v1.so").read_bytes():
                raise SystemExit("library mismatch")


def apple(mode):
    folder = out / "apple" / mode
    device, sim, intel = "aarch64-apple-ios", "aarch64-apple-ios-sim", "x86_64-apple-ios"
    for triple in (device, sim, intel):
        sdk(triple, mode, folder / triple)
    def archive(triple):
        return folder / triple / "lib/librynt_v1.a"
    fat = folder / "librynt_v1.a"
    run("xcrun", "lipo", "-create", archive(sim), archive(intel), "-output", fat)
    package = folder / "Rynt.xcframework"
    run("xcodebuild", "-create-xcframework", "-library", archive(device), "-headers", folder / device / "include",
        "-library", fat, "-headers", folder / sim / "include", "-output", package)
    for triple, target_os, arch in [(device,"iphoneos","arm64-apple-ios15.0"),
                                    (sim,"iphonesimulator","arm64-apple-ios15.0-simulator"),
                                    (intel,"iphonesimulator","x86_64-apple-ios15.0-simulator")]:
        sysroot = subprocess.check_output(["xcrun", "--sdk", target_os, "--show-sdk-path"], text=True).strip()
        lib = package / ("ios-arm64" if triple == device else "ios-arm64_x86_64-simulator") / "librynt_v1.a"
        flags = ["-target", arch, "-isysroot", sysroot, "-I", lib.parent / "Headers"]
        hosts(folder / triple, mode, "clang", "clang++", flags, [lib])


for mode in ("dev", "runtime"):
    if args.android:
        android(mode)
    elif args.ohos:
        native = args.ohos.resolve()
        bin_dir = native / "llvm/bin"
        shared(mode, "arm64-v8a", "aarch64-unknown-linux-ohos", bin_dir / "clang", bin_dir / "clang++",
               ["--target=aarch64-linux-ohos", "--sysroot=" + str(native / "sysroot"), "-fuse-ld=lld"])
    else:
        apple(mode)
