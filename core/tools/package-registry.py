#!/usr/bin/env python3
"""Create npm packages from the verified MIT release archives, not a local rebuild."""
import argparse
import hashlib
import json
from pathlib import Path
from zipfile import ZipFile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("archives", type=Path, help="MIT release directory containing SHA256SUMS")
parser.add_argument("out", type=Path)
args = parser.parse_args()
sums = {line.split()[1]: line.split()[0] for line in (args.archives / "SHA256SUMS").read_text().splitlines() if line.strip()}
for profile, name in (("dev", "@jetywolf/rynt"), ("runtime", "rynt-runtime")):
    archive = args.archives / f"rynt-0.1.0-web-{profile}.zip"
    assert hashlib.sha256(archive.read_bytes()).hexdigest() == sums[archive.name], archive
    target = args.out / name.replace("@", "").replace("/", "-")
    target.mkdir(parents=True, exist_ok=False)
    with ZipFile(archive) as z:
        for entry in z.namelist():
            if entry.startswith("rynt/"):
                rel = Path(entry).relative_to("rynt")
            elif entry.startswith("notices/") or entry in ("LICENSE", "LICENSE-MIT", "REUSE.toml", "SDK-ID"):
                rel = Path(entry)
            else:
                continue
            assert not rel.is_absolute() and ".." not in rel.parts and not entry.endswith("/")
            path = target / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(z.read(entry))
    meta = json.loads((target / "package.json").read_text())
    meta.pop("private")
    meta.update(name=name, description="RYNT deterministic kernel for Web and Node.js" + (" with development and diagnostics" if profile == "dev" else " (runtime only)"), homepage="https://rynt.dev", repository={"type": "git", "url": "git+https://github.com/jetywolf/rynt.git", "directory": "core"}, bugs={"url": "https://github.com/jetywolf/rynt/issues"}, keywords=["deterministic", "simulation", "wasm", "rules", "game-engine"], files=[p.name for p in sorted(target.iterdir()) if p.name != "package.json"])
    meta["exports"] = {".": meta["exports"]["./runtime"], **meta["exports"]}
    (target / "package.json").write_text(json.dumps(meta, indent=2) + "\n")
    (target / "README.md").write_text(f"""# {name}

RYNT is a deterministic, embeddable kernel. This MIT package contains the exact
WebAssembly and JS SDK payloads from the verified 0.1.0 MIT release.

```js
import {{ init, Program }} from "{name}/runtime"
import {{ readFile }} from "node:fs/promises"
const wasm = await readFile(new URL(import.meta.resolve("{name}/rynt.wasm")))
const ready = await init(wasm)
if (!ready.ok) throw new Error(ready.error.code)
```

Browser applications should serve the exported Wasm asset and pass its bytes
to `init`. The full `@jetywolf/rynt` package also exports `@jetywolf/rynt/dev` and
`@jetywolf/rynt/diagnostics`; `rynt-runtime` omits development functionality.

[Developer documentation](https://docs.rynt.dev/) ·
[Source](https://github.com/jetywolf/rynt) ·
[MIT release](https://github.com/jetywolf/rynt/releases/tag/v0.1.0-mit)

Keep the accompanying third-party notices when redistributing.
""")
