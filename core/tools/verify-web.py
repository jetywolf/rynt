#!/usr/bin/env python3
"""Assemble a stand-alone ES2022 project with both release SDK profiles."""
import argparse
import base64
import json
from pathlib import Path
import shutil
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("work", type=Path, help="new, independent TypeScript project")
work = parser.parse_args().work.resolve()
work.mkdir(parents=True)
for profile, folder in (("dev", "rynt"), ("runtime", "runner")):
    subprocess.run([sys.executable, root / "tools/build-sdk.py", "--web-only",
                    *([] if profile == "dev" else ["--runtime-only"])], check=True)
    shutil.copytree(root / "target/sdk" / profile / "rynt", work / folder)
for name in ("tsconfig.json", "flow.ts", "package.json", "index.html"):
    shutil.copy2(root / "examples/web" / name, work)
for src in (root / "tests/release").iterdir():
    if src.suffix in (".ts", ".mjs"):
        shutil.copy2(src, work)
data = {f.name: base64.b64encode(f.read_bytes()).decode("ascii")
        for group in ("m15", "m15-c") for f in sorted((root / "tests/fixtures" / group).iterdir())
        if f.is_file() and not f.name.startswith(".")}
(work / "files.ts").write_text("const source = " + json.dumps(data, indent=2) +
    "\nexport const fixtures = Object.fromEntries(Object.entries(source).map(([k, v]) => " +
    "[k, Uint8Array.from(atob(v), c => c.charCodeAt(0))]))\n")
(work / "exchange").mkdir()
subprocess.run(["tsc", "-p", "."], cwd=work, check=True)
subprocess.run(["node", "node.mjs", "exchange"], cwd=work, check=True)
print("Serve this project to test Main and Worker:", work)
