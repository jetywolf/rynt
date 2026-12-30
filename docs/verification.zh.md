# v0.1.0 发布验收范围

[接入指南](integration.zh.md) · [英文许可全文](../LICENSE) · [组件与第三方声明](../notices/README.md)

以下记录本版预编译内核与宿主的实测结果。这里不作其他平台、商店上架或任意未来工具链的兼容承诺。

| 目标 | 实际执行的检查 | 边界 |
| --- | --- | --- |
| macOS ARM64 | C 和 C++ 静态、动态链接，Rust 默认与发行配置，CMake 示例 | Apple Silicon |
| Linux ARM64 GNU | C、C++、Rust 可执行文件在 Linux ARM64 虚拟机运行 | 在 macOS 交叉编译，来宾 glibc 2.39 |
| iOS / iPadOS ARM64 | iPhone 17 和 iPad (A16) 模拟器分别运行 C、C++、Rust | 设备切片只编译和链接，未上真机 |
| Android ARM64 | 从 AAR 取出动态库，API 30 模拟器分别运行 C、C++、Rust 原生宿主 | NDK r27c，目标 API 24。未验收完整 Gradle 应用或真机 |
| Web | TypeScript 6.0.3 编译，Node 26.12.1 运行，Chrome 主线程和 Worker 互读 | ES 模块与 Wasm。未测试其他浏览器 |

原生 Rust 宿主和预编译库使用 Rust 1.94.0。运行示例验证恢复、分支和输入封闭。开发示例验证检查和提交、旧修订冲突、授权范围、故障传播、复演不改变原状态。C++ 还核对同一修订并发提交只有一次成功。Node 另测运行版及开发版的快照互读、错误隔离、返回缓冲区独立性与 256 次句柄生命周期。

跨端验收分别比对开发档 `archive`、程序 `packet`、待处理快照 `pending` 和提交后快照 `after`。事件序号超过 JavaScript 安全整数范围。Rust 读回各端文件，按原政策重建程序，复演、执行并比较字节。可按[接入示例](integration.zh.md)重跑 C 或 TypeScript 写入、Rust 读回。

## 文件边界

- 宿主包内可读代码限于 Rust 适配、头文件与类型声明、示例、离线安装和示例构建文件。示例 `meter.rynt` 是宿主程序数据。
- 原生内核仅以机器码交付，Web 内核是 Wasm，加载器为可读 JavaScript。标准库及工具链通知单独列在 [notices](../notices/README.md)。
- 调试信息、内嵌 LLVM 位码和源映射不属于交付内容。机器码仍可能包含符号、相对文件名、断言和错误消息。二进制分发无法防止分析和逆向工程。
- SHA-256 比对检测内容变化，没有提供发布者身份签名。更换许可、文件或平台后须重新生成摘要并验证。
