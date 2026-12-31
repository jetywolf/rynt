# 嵌入与宿主契约

[返回入口](../README.md) · [组件许可与随附声明](../notices/README.md) · [在线文档](https://docs.rynt.dev/)

交付应用、编辑器或导出模板时，按实际随附的组件保留对应声明。单独复制库文件、AAR、XCFramework 或 Web 目录时，还要从对应平台包的根目录取出适用的许可与第三方声明。只使用 MIT 接口代码时，保留该代码的 MIT 声明即可。

## 如何选择边界

每个进程或独立 JS 模块实例选择一套库。开发版已包含运行能力。同一个链接目标只链接一份，不要重复嵌入两份同名符号。开发文档、政策、修订和诊断应由可信宿主持有。只运行成品的宿主使用运行版和已构建的程序。SDK 不替宿主鉴权，不提供 UI、文件系统、网络服务或业务领域模型。

### Rust

推荐直接使用源码包：`cargo add rynt@0.2.0`，编辑与诊断使用 `cargo add rynt@0.2.0 --features dev`。见[源码安装指南](https://docs.rynt.dev/install/#package-managers)。以下是离线预编译库适配层说明。

Cargo 的库名是 `rynt`，包名是 `rynt-sdk`。原生适配层公开类型和句柄所有权，采用 C ABI 的字段结构。它有自己的接口，依赖其他 Rust API 的代码需要按下表接入。

| 操作 | 入口 | 输入与输出 |
| --- | --- | --- |
| 加载与实例化 | `Program::load`、`describe`、`start`、`restore` | 原始程序字节和 `Limits`，参数用 `Fields`，恢复用匹配的快照 |
| 推进与观察 | `Instance::feed`、`step`、`observe` | `Event` 数组、`Step`、`Observation` |
| 复制状态 | `snapshot`、`fork` | 自有字节或独立实例 |
| 修订与构建 | `dev::Document::open`、`read`、`check`、`commit`、`save`、`build` | 政策和定义用 `record!` 与 `list!`，修订用不透明的 `Revision` |
| 故障与来源 | `dev::diagnostics::{check_coverage, replay}` | 受控接收者、规则范围和 `TraceLimits` |

`Value::I64` 表示整数，`Value::F64` 只接受有限数。记录键按字节顺序编码。表达式用有序列表，例如 `list!["add", list!["old", "count"], list!["const", "i64", 1]]`。记录和元组的完整字段分别见[运行](../types/runtime.d.ts)、[开发](../types/dev.d.ts)与[诊断](../types/diagnostics.d.ts)声明。协议空值 `Value::Null` 用于无预约等约定位置。

Cargo 默认按目标三元组与 `dev` 特性选包。安装在别处时设置 `RYNT_SDK_DIR` 为含 `SDK-ID` 的绝对路径。更换版本、平台或配置后切换目录。构建脚本核对标记与文件，摘要检查由 [install.py](../scripts/install.py) 完成。混用配置会造成构建失败。原生静态链接的 Rust 宿主应在升级 Rust 工具链后重新验证，已测工具链见[验收记录](verification.zh.md)。

### 桌面 C / C++

下列命令从 SDK 根目录执行。先按[入口](../README.md)安装对应包。需要 CMake、C99 和 C++14 工具链。Linux 上将 `macos-arm64` 替换为 `linux-arm64-gnu`。

```sh
cmake -S examples/native -B examples/native/build -DRYNT_SDK_DIR="$PWD/native/macos-arm64/dev"
cmake --build examples/native/build
ctest --test-dir examples/native/build --output-on-failure
mkdir -p examples/native/build/exchange
examples/native/build/editor_c examples/native/build/exchange
cargo run --offline --locked --features dev --example exchange -- examples/native/build/exchange
```

换用运行版时选择独立构建目录，只生成 `meter`。它接收 [meter.rynt](../examples/meter.rynt) 的文件路径。示例静态链接。macOS 如需动态链接，配置 `@rpath/librynt_v1.dylib` 的查找位置，并按宿主要求处理嵌入和签名。

四个头文件分别描述[运行 ABI](../include/rynt.h)、[结构读写](../include/rynt_wire.h)、[修订](../include/rynt_dev.h)和[诊断](../include/rynt_diagnostics.h)。切片在调用期间借用，输出参数有效且不得重叠。程序、快照、开发档、修订传原始字节。接收者传不含终止符的 ID。结构化记录用 `rynt_writer` 按键排序写入，检查 `failed`。读取字段得到的切片借用父回复。

成功和失败都要处理回复，交给同一 SDK 的 `rynt_v1_bytes_drop`。修订可用 `rynt_body(rynt_field(reply, "revision"))` 取得，在释放父回复前复制或使用。程序可并发读取，文档可并发提交，同一实例的调用须串行。各句柄由创建它的库释放一次，销毁前结束所有在途调用。Rust 包装自动释放句柄。程序释放后，已启动的实例可继续使用。

### iOS 和 Android

- 在 Xcode 的目标中链接 `Rynt.xcframework`，静态库选择不嵌入。模拟器和设备均为 ARM64，按 SDK 选择切片。Rust 对应 `aarch64-apple-ios-sim`、`aarch64-apple-ios`。只通过一条路径链接内核。
- Android 将 `rynt.aar` 加入 Gradle 依赖并启用 Prefab。CMake 使用 `find_package(rynt REQUIRED CONFIG)`，链接 `rynt::rynt_v1`。包只含 `arm64-v8a`。用 Rust 时目标为 `aarch64-linux-android`，配置 NDK 的 `aarch64-linux-android24-clang` 链接器。安装脚本从同一 AAR 提取 `jni/arm64-v8a/librynt_v1.so` 用于链接。确保最终应用仅打包一份对应的动态库。
- 移动端验收覆盖原生宿主调用，应用外壳、签名、商店和实际设备由接入项目另行验证。

### TypeScript / JavaScript

使用支持 ES2022 的 TypeScript 编译器和 Node。在干净的 SDK 根目录执行。示例无 npm 运行依赖。

```sh
python3 scripts/install.py ./packages/rynt-0.1.0-web-dev.zip
cp -R native/web/dev/rynt examples/web/
cd examples/web
tsc -p tsconfig.json
node node.mjs
python3 -m http.server 8080 --bind 127.0.0.1
```

打开 [本机页面](http://127.0.0.1:8080/) 检查 `Main OK` 和 `Worker OK`。Node 可追加一个已有空目录作为参数，输出四份文件供 Rust 的 `exchange` 示例读回。仅运行时复制运行版的整个 `rynt/` 目录，导入 `runtime.js`。勿混用不同包的 Wasm 和 JS。每个模块实例初始化一次，向 `init` 传受信的字节或已编译的 `WebAssembly.Module`。流式编译需要服务器返回 `application/wasm`。Worker 独立初始化，只传可移交的数据。整数用 `bigint`，检查 `result.ok`，结束后对文档、程序和实例调用 `dispose()`。

## 运行、修订和诊断

1. 可信宿主确定 `writable` 与 `protect`，提供第一次完整定义。根据 `read` 返回的同一基础修订执行 `check` 和 `commit`。提交时重新核验。只有 `yes` 更新文档，`no` 和 `unknown` 保留原修订。收到 `conflict` 后重读并合并。重新打开开发档时重新传入政策并获取修订。
2. `save` 保存开发档，`build` 生成程序。运行时设置字节、事件、求值预算。调用 `feed(6, events)` 后，所有时刻小于 6 的输入已封闭。每个源的序号按时间排序后须严格递增。空批可推进输入边界。调用 `step` 直到等待更多输入或结束，送入 `END` 后不可再追加。
3. `observe` 只能读取指定出口，空批次可能保留上次交付。对每次 `Advanced(t)` 核对 `event.at == t`。调用错误、核验结论和运行信号各自处理。算术等规则故障可能作为信号送达，未触发的规则也可能没有新事件。
4. 在开发侧以 `check_coverage` 检查必要输出绑定。在 `feed` 之后、`step` 之前，给 `replay` 传入被检查规则与完整上游。缺少依赖返回 `denied`，修订或程序不匹配返回 `conflict`。无可见批次返回空值。若 `truncated` 为真，缺失的事实不能用于排除原因。复演不推进原实例。
5. 快照包含完整程序，需用匹配的程序恢复。变更定义时另行设计状态迁移。开发档、快照与诊断可能包含敏感内容。宿主负责访问控制、来源校验、备份和外部效果的幂等处理。
