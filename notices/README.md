# RYNT SDK 0.1.0 component and third-party notices

The [release record](../LICENSE) identifies the licensor and effective date.
This guide summarizes the license boundaries for SDK 0.1.0. Third-party
licenses apply independently. See the full terms for details.

## Proprietary Kernel

| Component | Files or payload | License identifier |
| --- | --- | --- |
| Runtime (`runtime`) | Compiled program execution, state, scheduling, observation, snapshots and branching | `LicenseRef-RYNT-Community-1.0` |
| Development (`dev`) | Runtime plus compiled editing, verification, build, diagnostic and tracing functions | `LicenseRef-RYNT-Community-1.0` |

Both profiles use Sections 1–20 of [RYNT Community License 1.0](../LICENSE).
Developers can ship a paid editor with Development,
and its users can sell applications with Runtime. The license covers further
generations of tools and products. Supplying the proprietary Kernel as a
standalone SDK or a simple rebrand requires separate written permission.

## Open Components

The following entries use the SPDX identifier `MIT`. Schedule B of
[LICENSE](../LICENSE) contains the complete notice, also provided
separately as `LICENSE-MIT`. The host repository's `REUSE.toml` identifies
individual files without changing their contents. Retain the copyright and
permission notice in copies or substantial portions of the Open Components.
A project using only MIT materials has no Community License obligations.

| Component | First-party material covered |
| --- | --- |
| Rust adapter | `rust/lib.rs`, `rust/abi.rs`, `rust/wire.rs`, `rust/dev.rs`, `rust/build.rs`, `Cargo.toml`, `Cargo.lock` |
| C/C++ interface and helpers | `rynt.h`, `rynt_wire.h`, `rynt_dev.h`, `rynt_diagnostics.h`, including copies in SDK headers, Prefab and XCFramework slices |
| JavaScript bindings | `rynt/sdk.js`, `rynt/runtime.js`, `rynt/dev.js`, `rynt/diagnostics.js` and the binding manifest `rynt/package.json` |
| TypeScript declarations | `runtime.d.ts`, `dev.d.ts` and `diagnostics.d.ts` in `types/` or `rynt/` |
| Host examples | `examples/*.rs`, `examples/meter.rynt`, native source and CMake files in `examples/native/`, Web example sources, markup and project files in `examples/web/` |
| Setup and documentation | `scripts/install.py`, the host `README.md`, SDK integration and verification guides, public interface specifications |

An installed SDK, third-party dependency or linked Kernel keeps its own
terms even inside an example directory. The sample program `meter.rynt`
is data. A user's own program, output, archive or snapshot is governed by
Section 9 and the rights in its contents. The example's MIT license does
not apply automatically to user work.

## Mixed packages

Use the entry for the file within the archive. A package may contain
only the components for its profile.

| Delivery | Community License 1.0 | MIT |
| --- | --- | --- |
| Rust host | Kernel linked from a separately installed platform library | Rust host wrapper, build script and examples |
| macOS | `lib/librynt_v1.a` and `lib/librynt_v1.dylib` | Headers under `include/` |
| Linux | `lib/librynt_v1.a` | Headers under `include/` |
| iOS and iPadOS | Both device and simulator copies of `librynt_v1.a` in `Rynt.xcframework` | Each slice's `Headers/` |
| Android | `librynt_v1.so` in the JNI and Prefab library directories of `rynt.aar`, and the extracted copy | Headers in `include/` and the AAR's Prefab include directory |
| Web and Node | `rynt/rynt.wasm`, including a copy delivered to the browser or a worker | JavaScript bindings, module manifest and TypeScript declarations |

Archive descriptors, `SDK-ID` and checksums may accompany the package.
RYNT names and artwork are subject to Section 11. Legal texts retain their
own terms. A license identifier for one component is not a license for
the entire download.

## Notices to pass on

- **Kernel.** Preserve the supplied notices. Include the issued `LICENSE`
  with its release record and schedules, or a stable, accessible link to a
  copy that recipients can save. Include a local copy for offline recipients.
  A legal information page or notices directory is sufficient. A splash
  screen is optional.
- **Open Components.** Supply the full MIT notice in Schedule B or the
  identical `LICENSE-MIT` wherever MIT requires it. A link alone does not
  replace that notice. Retain other applicable attribution notices.
- **Third-party materials.** Carry the notices and terms required for the
  specific material included. Keep this information with an exported
  application as well as with the tool used to build it, as applicable.

An example of a short credit to accompany the required documents follows.

> This product includes RYNT SDK 0.1.0 components. The RYNT Kernel is
> supplied under RYNT Community License 1.0. RYNT interface code is
> supplied under the MIT License. See the accompanying licenses and
> third-party notices.

## Third-party materials

| File in this directory | Scope |
| --- | --- |
| [Rust-1.94.0-library.html](Rust-1.94.0-library.html) | Rust standard library and dependency copyright notices, licensing options and exceptions as provided with Rust 1.94.0 |
| [Apache-2.0.txt](Apache-2.0.txt), [MIT.txt](MIT.txt), [LLVM-exception.txt](LLVM-exception.txt) | Reference texts for the upstream materials that invoke them. The generic upstream MIT form is separate from the RYNT notice in Schedule B. |
| `NDK-r27c-toolchain.txt` and `NDK-r27c-sysroot.txt` | Android NDK r27c upstream inventories, included with the Android and host notice sets |

These inventories cover more software than a given binary necessarily
contains. The original component notices control. Check additional
dependencies supplied by the host, such as a separately bundled C++ runtime,
against their own licenses. No third-party notice grants rights in the
proprietary RYNT implementation.
