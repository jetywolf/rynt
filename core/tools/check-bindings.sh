#!/bin/sh
# macOS/Linux host acceptance. Browser main/Worker run separately (bindings.zh.md).
set -eu
cd "$(dirname "$0")/.."
export CARGO_INCREMENTAL=0
python3 tools/build-sdk.py
python3 tools/build-sdk.py --runtime-only
work=$(mktemp -d "$PWD/target/hosts.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$work/c" "$work/ts"
dev="$PWD/target/sdk/dev"
run="$PWD/target/sdk/runtime"

# Only public headers and the packaged library are visible here.
native() {
    sdk=$1; shift
    "$@" -Wall -Wextra -Werror -pedantic -I"$sdk/include" -L"$sdk/lib" -lrynt_v1 -Wl,-rpath,"$sdk/lib"
}
native "$dev" "${CC:-cc}" -std=c99 examples/native/main.c -o "$work/c-host"
native "$dev" "${CXX:-c++}" -std=c++14 -pthread examples/native/main.cpp -o "$work/cpp-host"
native "$run" "${CC:-cc}" -std=c99 tests/bindings/runtime.c -o "$work/runner"
"$work/c-host" "$work/c"
"$work/cpp-host"
"$work/runner"

node tests/bindings/web.mjs
cp -R examples/web "$work/web"
cp -R "$dev/rynt" "$work/web/"
cp sdk/v1/meter.ts "$work/web/rynt/"
(
    cd "$work/web"
    tsc -p .
    node node.mjs "$work/ts"
    cd rynt
    echo '{"extends":"../tsconfig.json","include":["meter.ts"]}' > tsconfig.json
    tsc -p .
    node --input-type=module <<'JS'
import { readFileSync } from "node:fs"
import { init } from "./runtime.js"
import { example } from "./meter.js"
const ready = await init(readFileSync("rynt.wasm"))
if (!ready.ok || example().updated.state.total !== 5n) throw new Error("meter")
console.log("M1.0 TypeScript meter OK")
JS
)
for artifact in packet archive pending after; do
    cmp "$work/c/$artifact" "$work/ts/$artifact"
done
cargo build --target-dir target --release --offline --locked --features dev --lib
rustc --edition 2021 tests/bindings/exchange.rs --extern rynt=target/release/librynt.rlib -o "$work/rust"
"$work/rust" "$work/c" "$work/ts"
