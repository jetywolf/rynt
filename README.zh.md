# RYNT

[下载 SDK](https://docs.rynt.dev/install/) · [快速开始](https://docs.rynt.dev/quickstart/) · [GitHub Release](https://github.com/jetywolf/rynt/releases/tag/v0.1.0-mit) · [English docs](https://docs.rynt.dev/)

RYNT 是可嵌入的确定性动态系统内核。宿主定义输入、规则、记忆和观察出口，选择何时推进，并负责界面、存储、权限和外部效果。开发版可编辑、核验、构建和诊断。运行版只执行已构建的程序。

| 需要做的事 | 选择 | 示例 |
| --- | --- | --- |
| 读取现成程序、推进、观察、存档或分支 | `runtime` | [Rust](examples/runtime.rs) · [C](examples/native/runtime.c) |
| 实现编辑器、构建程序和定位故障 | `dev`，已含运行能力 | [Rust](examples/editor.rs) · [C](examples/native/main.c) · [C++](examples/native/main.cpp) · [TypeScript](examples/web/flow.ts) |
| 用 Rust 复核 C 或 TypeScript 的产物 | `dev` | [跨语言读回](examples/exchange.rs) |

## 包管理器安装

在已有项目中按需选择运行版或开发版。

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

Rust 0.2.0 直接编译完整内核源码；npm 包采用 SDK 0.1.0 / ABI v1。[安装指南](https://docs.rynt.dev/install/#package-managers)。

## 许可与分发

RYNT 内核、开发版核验器与 SDK 均使用 [MIT 许可证](LICENSE)，支持商业嵌入、修改与再分发。第三方组件保留原有许可及声明，见 [notices/README.md](notices/README.md)。

[完整源码](https://github.com/jetywolf/rynt/tree/main/core)位于 `core/`，包括运行时、开发期核验器、诊断、语言绑定与独立测试。宿主包仍然提供离线链接预编译库的适配器。

```sh
git clone https://github.com/jetywolf/rynt.git
cd rynt/core
cargo test --locked --offline --all-features
python3 tools/build-sdk.py --native-only
```

当前下载是 0.1.0 的 MIT 许可重发行版，ABI 和运行能力不变。请配套使用同一发行版校验清单与宿主包；原始 v0.1.0 历史发行文件保留。

## 下载与离线安装

克隆本仓库或将 [宿主包](https://docs.rynt.dev/downloads/v0.1.0-mit/rynt-0.1.0-sdk-hosts.zip) 解压到空目录。另从[官网下载页](https://docs.rynt.dev/install/)选取平台包，放入本目录下的 `packages/`。也可以在本目录执行下面的命令下载并运行 macOS ARM64 示例。已备好平台包时可跳过下载。

```sh
PACKS=./packages
mkdir -p "$PACKS"
for mode in runtime dev; do
  name="rynt-0.1.0-macos-arm64-$mode.zip"
  curl -fSL "https://docs.rynt.dev/downloads/v0.1.0-mit/$name" -o "$PACKS/$name"
done
python3 scripts/install.py "$PACKS/rynt-0.1.0-macos-arm64-runtime.zip" "$PACKS/rynt-0.1.0-macos-arm64-dev.zip"
cargo run --offline --locked --example runtime
cargo run --offline --locked --features dev --example editor
```

运行示例应显示 `restored 5, live 6, fork 7`。开发示例应定位到 `rules.ratio.value`。安装只校验本地文件并解包至 `native/<平台>/<配置>`，支持重复执行，不覆盖不同内容。仓库内 [SHA256SUMS](SHA256SUMS) 固定十个平台包的摘要。交付目录的清单另含宿主包。摘要用于比对内容，须从可信渠道取得清单。

| 平台代号 | 内容和验收范围 |
| --- | --- |
| `macos-arm64` | 静态库、动态库和 C 头文件，Apple Silicon 原生运行 |
| `linux-arm64-gnu` | 静态库和 C 头文件，ARM64 Linux 虚拟机，glibc 2.39 |
| `ios-arm64` | XCFramework。ARM64 iPhone、iPad 模拟器执行，设备切片只验证编译链接 |
| `android-arm64-v8a` | AAR、Prefab、C 头文件。最低目标 API 24，在 API 30 ARM64 模拟器执行 |
| `web` | ES 模块、类型声明和 WebAssembly。Node、Chrome 主线程与 Worker |

本版范围仅含表中目标。Rust 原生适配层使用 C ABI v1，Web 使用 TypeScript / JavaScript 绑定。需自行准备目标平台工具链。

## 接入自己的工程

把本目录作为与应用并列的 `rynt-sdk`。在应用的 `Cargo.toml` 添加路径依赖。只执行程序时删去 `features` 并安装对应的运行版。

```toml
[dependencies]
rynt = { package = "rynt-sdk", path = "../rynt-sdk", features = ["dev"] }
```

将 [editor.rs](examples/editor.rs) 复制为应用的 `src/main.rs`，在应用目录运行 `cargo run --offline`。适配层由 Cargo 编译，通过 ABI 连接预编译内核，不下载代码，不要求访问其他仓库。运行示例用 `include_bytes!`，复制时将 [meter.rynt](examples/meter.rynt) 一起放在源文件旁。

其他接入方式见[接入指南](docs/integration.zh.md)，包括 CMake、移动端、浏览器、修订与诊断。另见[验收边界](docs/verification.zh.md)和[第三方声明](notices/README.md)。
