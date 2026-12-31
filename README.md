# RYNT

[简体中文](README.zh.md) · English

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

**An open-source embeddable kernel for deterministic dynamical systems.**
Define rules, advance logical time, observe authorized results, save state,
fork from snapshots, replay diagnostics, and safely verify revisions.
No model or network service is required at runtime.

[Website](https://rynt.dev/) · [Developer documentation](https://docs.rynt.dev/) · [Install SDK](https://docs.rynt.dev/install/#package-managers) · [MIT release](https://github.com/jetywolf/rynt/releases/tag/v0.1.0-mit)

## Install

Install in an existing project. Choose runtime or development as needed.

```sh
# Rust runtime
cargo add rynt@0.2.0
# Rust development (includes runtime)
cargo add rynt@0.2.0 --features dev

# JavaScript / Wasm: choose either full SDK or runtime only
npm install @jetywolf/rynt@0.1.0
# or
npm install rynt-runtime@0.1.0
```

The Rust crate 0.2.0 builds the complete kernel from source. The npm packages use SDK 0.1.0 / ABI v1. [Installation guide](https://docs.rynt.dev/install/#package-managers).

## Build from source

The complete Rust runtime, development kernel, verification and diagnostics,
native and Wasm bindings, examples and tests are in [core/](https://github.com/jetywolf/rynt/tree/main/core).
The runtime depends only on the Rust standard library.

```sh
git clone https://github.com/jetywolf/rynt.git
cd rynt/core
cargo test --locked --offline --all-features
python3 tools/build-sdk.py --native-only
rustup target add wasm32-unknown-unknown
python3 tools/build-sdk.py --web-only
```

See the [source build guide](https://github.com/jetywolf/rynt/blob/main/core/README.md)
and [platforms and versions](https://docs.rynt.dev/versions/). Building on a
target is not equivalent to native acceptance on that target.

## Prebuilt SDK

The repository root contains host adapters, C headers, TypeScript interface
declarations and examples. The SDK includes Runtime (execute programs) and
Development (Runtime plus revision verification, authoring and diagnostics).
The MIT edition is a licensing-only reissue of the 0.1.0 verified binaries;
the ABI and runtime behavior have not changed. Use the host kit and
SHA256SUMS from the same MIT release, rather than mixing checksum sets.

To install a native platform archive from the downloads page, unpack the
host kit, place the matching platform ZIP beside it, and run:

```sh
python3 scripts/install.py packages/rynt-0.1.0-macos-arm64-runtime.zip
cargo run --offline --locked --example runtime
```

The public SDK packages cover macOS ARM64, Linux ARM64 GNU, iOS/iPadOS
ARM64, Android arm64-v8a, and Web/Node. The iOS/iPadOS device slices were
linked and verified in the simulator, not run on physical devices. Consult
the documentation for the exact acceptance boundary.

## Licensing

RYNT's first-party source, kernel binaries, host adapters, examples and
SDK interfaces are released under [MIT](LICENSE). Commercial embedding,
modification and redistribution are allowed under the MIT terms.
Third-party materials retain their own licenses; see [notices](notices/README.md).
The original 0.1.0 release remains available with its original checksums.
The MIT grant covers the first-party 0.1.0 implementation, including earlier
verified binaries, without changing the notices of third-party components.
