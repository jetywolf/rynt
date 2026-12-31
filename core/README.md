# RYNT core

A deterministic, embeddable dynamic-system kernel with explicit state,
logical-time event batches, authorized observations, snapshots/forks, and
development-time definition verification and diagnostics.

The runtime is the default feature; enable `dev` for definition authoring
and verification. Rust source is shared by C, C++ and Web/Wasm adapters;
it has no third-party Rust crate dependencies.

## Source distribution

```sh
cargo add rynt@0.2.0
cargo add rynt@0.2.0 --features dev
```

For JavaScript/Wasm install `@jetywolf/rynt@0.1.0` (full SDK) or
`rynt-runtime@0.1.0` (runtime only) using npm. See the [package manager installation guide](https://docs.rynt.dev/install/#package-managers).

The Rust package version 0.2.0 is the full source-based kernel. Earlier
RYNT 0.1.0 on crates.io was a native binary adapter; the v1 ABI and SDK
0.1.0 binary distributions remain unchanged.

## Build and test

From this directory, using Rust 1.81+ and Python 3:

```sh
cargo test --locked --offline
cargo test --locked --offline --all-features
cargo run --manifest-path examples/standalone/Cargo.toml --locked --offline
cargo run --manifest-path examples/editor/Cargo.toml --locked --offline
python3 tools/build-sdk.py --native-only
rustup target add wasm32-unknown-unknown
python3 tools/build-sdk.py --web-only
```

`tools/build-sdk.py --runtime-only` builds the smaller runtime profile.
`--target` selects a native Rust target with the appropriate linker.
The SDK interfaces live under `sdk/v1/`; the host integration examples
are under `examples/`, and cross-language fixtures under `tests/`.

The public developer guide is at <https://docs.rynt.dev/>.
Public binary archives and platform scope are described there and in the
repository README. Tests may be run locally; do not interpret cross-compilation
or emulator evidence as physical-device acceptance.

The core is [MIT licensed](LICENSE). Preserve applicable copyright and
third-party notices when distributing a built library.
