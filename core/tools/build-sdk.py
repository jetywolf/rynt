#!/usr/bin/env python3
"""Build a relocatable SDK from the local Rust sources. No package registry."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess

root = Path(__file__).resolve().parents[1]
sdk = root / "sdk/v1"
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--runtime-only", action="store_true", help="omit authoring and diagnostics")
part = parser.add_mutually_exclusive_group()
part.add_argument("--native-only", action="store_true")
part.add_argument("--web-only", action="store_true")
part.add_argument("--static-only", action="store_true", help="only the native archive, no target linker needed")
parser.add_argument("--target", help="native Rust target triple (requires target SDK/linker)")
parser.add_argument("--out", type=Path, help="SDK output directory")
args = parser.parse_args()
profile = "runtime" if args.runtime_only else "dev"
out = args.out or root / "target/sdk" / profile
if args.static_only and not args.out:
    out = out / "static"
if args.target and not args.out:
    out = out / args.target


def compile_sdk(target=None):
    cmd = ["cargo", "build", "--release", "--locked", "--offline", "--target-dir", "target",
           "--manifest-path", "bindings/Cargo.toml", "--message-format=json-render-diagnostics"]
    if args.static_only:
        cmd[1] = "rustc"
        cmd += ["--lib", "--crate-type", "staticlib"]
    if target:
        cmd += ["--target", target]
    if not args.runtime_only:
        cmd += ["--features", "dev"]
    messages = subprocess.check_output(cmd, cwd=root, text=True)
    for line in messages.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message["target"]["name"] == "rynt_v1":
            return [Path(f) for f in message["filenames"]]
    raise RuntimeError("missing rynt_v1 artifacts")


def native():
    inc, lib = out / "include", out / "lib"
    inc.mkdir(parents=True, exist_ok=True)
    lib.mkdir(parents=True, exist_ok=True)
    if args.runtime_only and (inc / "rynt_dev.h").exists():
        parser.error("choose a fresh output directory for the runtime SDK")
    files = compile_sdk(args.target)
    for name in ["rynt.h", "rynt_wire.h"] + ([] if args.runtime_only else ["rynt_dev.h", "rynt_diagnostics.h"]):
        shutil.copy2(sdk / name, inc)
    for f in files:
        if f.is_file():
            shutil.copy2(f, lib)
            # MSVC linkers also produce an import library for the DLL.
            if f.suffix == ".dll" and Path(str(f) + ".lib").exists():
                shutil.copy2(str(f) + ".lib", lib)


def web():
    dest = out / "rynt"
    dest.mkdir(parents=True, exist_ok=True)
    if args.runtime_only and (dest / "dev.js").exists():
        parser.error("choose a fresh output directory for the runtime SDK")
    wasm = next(f for f in compile_sdk("wasm32-unknown-unknown") if f.suffix == ".wasm")
    shutil.copy2(wasm, dest / "rynt.wasm")
    source = root / "bindings/js"
    code = (source / "runtime.js").read_text()
    modules = {"runtime": "init, Program, Instance"}
    if not args.runtime_only:
        code += (source / "dev.js").read_text()
        modules.update(dev="Document", diagnostics="checkCoverage, replay")
    (dest / "sdk.js").write_text(code)
    exports = {"./rynt.wasm": "./rynt.wasm"}
    for module, symbols in modules.items():
        (dest / (module + ".js")).write_text(f'export {{ {symbols} }} from "./sdk.js"\n')
        shutil.copy2(sdk / (module + ".d.ts"), dest)
        exports["./" + module] = {"types": "./" + module + ".d.ts", "default": "./" + module + ".js"}
    package = dict(name="rynt", version="0.1.0", private=True, type="module", license="MIT", exports=exports)
    (dest / "package.json").write_text(json.dumps(package, indent=2) + "\n")


if not args.web_only:
    native()
if not args.native_only and not args.static_only:
    web()
print(f"RYNT v1 {profile} SDK -> {out.resolve()}")
