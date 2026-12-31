# RYNT FFI

Native C ABI and WebAssembly transport of the RYNT kernel v1.
Build a shared or static native library with `cargo build --release`, or Wasm
with `cargo build --release --target wasm32-unknown-unknown`. Enable `dev` for
editing and diagnostics. The public [v1 headers](https://github.com/jetywolf/rynt/tree/main/core/sdk/v1) and the [integration guide](https://docs.rynt.dev/) describe the ABI.

The package version 0.2.0 marks Rust source distribution; the v1 ABI is unchanged
from SDK 0.1.0. MIT licensed.
