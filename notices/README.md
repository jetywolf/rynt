# RYNT SDK 0.1.0 (MIT distribution)

The RYNT kernel, including both the runtime and development profiles, host
interfaces, bindings, examples and first-party documentation are released
under the [MIT License](../LICENSE). The complete text is also included as
`LICENSE-MIT` for consumers of earlier host-kit layouts.

You may use, modify and commercially redistribute the kernel and SDK,
including embedding them in proprietary applications, subject to the MIT
copyright and permission notice requirements. Third-party components retain
their original licenses and notices; a user-created definition or application
does not automatically inherit the kernel license. RYNT names and marks are
not granted as trademarks by the software license.

The MIT edition reissues the verified 0.1.0 runtime/development binaries
without changing their compiled implementation or ABI. Earlier archives
remain separately available with their original checksums. The MIT grant
also applies to the first-party implementation of those 0.1.0 binaries;
retain applicable third-party notices in either case.

## Third-party materials

| File in this directory | Scope |
| --- | --- |
| [Rust-1.94.0-library.html](Rust-1.94.0-library.html) | Rust standard library and dependency copyright notices, licensing options and exceptions as provided with Rust 1.94.0 |
| [Apache-2.0.txt](Apache-2.0.txt), [MIT.txt](MIT.txt), [LLVM-exception.txt](LLVM-exception.txt) | Reference texts for the upstream materials that invoke them. The generic upstream MIT form is separate from the RYNT copyright notice. |
| `NDK-r27c-toolchain.txt` and `NDK-r27c-sysroot.txt` | Android NDK r27c upstream inventories, included with the Android and host notice sets |

These inventories cover more software than a given binary necessarily
contains. The original component notices control. Check additional
dependencies supplied by the host, such as a separately bundled C++ runtime,
against their own licenses. The first-party RYNT implementation is available under the MIT License.
