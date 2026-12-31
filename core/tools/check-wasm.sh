#!/bin/sh
# This exports only a test function, not a JavaScript SDK.
set -eu
cd "$(dirname "$0")/.."
target=wasm32-unknown-unknown
out=target/$target/release
cargo build --offline --locked --lib --release --target-dir target --target "$target"
rustc --edition 2021 --target "$target" --crate-type cdylib -O -C panic=abort \
    --extern "rynt=$out/librynt.rlib" tests/portable.rs -o "$out/check-runtime.wasm"
node - "$out/check-runtime.wasm" <<'JS'
const moduleBytes = require('node:fs').readFileSync(process.argv[2]);
const compiled = new WebAssembly.Module(moduleBytes);
if (WebAssembly.Module.imports(compiled).length) throw new Error('Unexpected host imports');
const runtime = new WebAssembly.Instance(compiled);
const result = runtime.exports.check_runtime();
if (result !== 5567) throw new Error('Wrong result ' + result);
console.log('Wasm OK: both snapshots byte-identical, totals 5/5/6/7, no host imports');
JS

# Compile the optional authoring host separately from the runtime-only check.
cargo build --offline --locked --lib --release --features dev --target-dir target --target "$target"
rustc --edition 2021 --target "$target" --crate-type cdylib -O -C panic=abort \
    --cfg 'feature="dev"' --extern "rynt=$out/librynt.rlib" tests/editor_portable.rs -o "$out/check-editor.wasm"
node - "$out/check-editor.wasm" <<'JS'
const compiled = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[2]));
if (WebAssembly.Module.imports(compiled).length) throw new Error('Unexpected host imports');
const editor = new WebAssembly.Instance(compiled);
if (editor.exports.check_editor() !== 205) throw new Error('Editor mismatch');
console.log('Wasm editor OK: v1 packet and development archive byte-identical, edited total 205');
JS

rustc --edition 2021 --target "$target" --crate-type cdylib -O -C panic=abort \
    --cfg 'feature="dev"' --extern "rynt=$out/librynt.rlib" tests/diagnostics_portable.rs -o "$out/check-diagnostics.wasm"
node - "$out/check-diagnostics.wasm" <<'JS'
const compiled = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[2]));
if (WebAssembly.Module.imports(compiled).length) throw new Error('Unexpected host imports');
const host = new WebAssembly.Instance(compiled);
if (host.exports.check_diagnostics() !== 851) throw new Error('Diagnostics mismatch');
console.log('Wasm diagnostics OK: four propagation sites, one committed operation, state 8/5/1');
JS
