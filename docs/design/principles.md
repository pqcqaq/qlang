# 设计原则

## 总原则

Qlang 的设计标准是工程可用性与长期可维护性。每节先给结论，再标落地状态。能力事实源见[当前支持基线](/roadmap/current-supported-surface)。

## 1. 小核心，大能力

结论：核心保持小，复杂能力走四条路：编译器推断、标准库抽象、工具链自动化、分层的 `unsafe` 扩展。

新增语法前先回答三点：是否减少真实样板、是否保持语义一致、是否给编译器与 LSP 带来可控复杂度。

现状：`unsafe {}` 块、`*const T` / `*mut T` 类型、`*p` 解引用与 `&x` 取地址已落地，两者都要求 `unsafe {}` 包裹。`*p = v` 指针写穿（只对 `*mut T`）与指针算术/比较也已落地，同样要求 `unsafe {}`（2026-12-02 实测：`unsafe { *writable = 42 }` + `writable + 1` 经 `ql build --emit exe` 运行返回 42）。

## 2. 默认安全，显式越界

结论：危险边界必须显式出现。

缺失值用 `Option[T]`，错误用 `Result[T, E]`，原始指针与 FFI 危险段放进 `unsafe`，并发共享走受控容器或 actor。

现状：`Option[T]` 与 `Result[T, E]` 来自 `std.option` / `std.result` 包，不是内建 prelude。`unsafe` 已门控裸指针的解引用、取地址、写穿与指针算术。并发容器与 actor 仍是设计方向。

整数算术的失败边界：`/` 与 `%` 的分母为 0（以及有符号的 `INT_MIN / -1`、`INT_MIN % -1`）、`<<` 与 `>>` 的位数超出 `0..位宽` —— 编译期可知时是编译错误（`division by zero`、`remainder by zero`、`shift amount `N` is out of range for `U8``（宽度取左操作数自己的类型，实测于 2026-12-03）`），运行期才可知时是 trap（`llvm.trap`，进程以 `0xC000001D` 终止），不会静默回绕或裸崩。有符号的 `+`、`-`、`*` 溢出一律按二补数回绕，不做运行期检查；常量折叠与运行期用同一套 wrapping 语义。

## 3. 简单的表面语法，强约束的语义

结论：表面语法熟悉，复杂度放在语义层。

表面用 C 家族块结构与 `fn`、`struct`、`enum`、`trait`、`impl`。语义层承担默认值、移动推断、穷尽匹配、发送性与共享性检查（借用与生命周期不在当前路线图，见 §3 现状）。

现状：移动后使用检查已落地，覆盖 `move self` 与 `move` 闭包捕获。非穷尽 `match` 报错（`match is not exhaustive: ...`），落空路径在 MIR 里终止而不是并入后继块。自动借用、发送性与共享性检查未实现。所有权模式的完整定义（复制 / 静默移动 / `move`）、检查覆盖不到的地方与借用为何不在路线图上，见 `docs/design/ownership.md`。`String` 是这条规则唯一的豁免面、也是唯一的过渡形态：今天可复制、由 `free_string` 手动释放（误释放已由运行期闸门 fail-closed 拒绝，2026-12-05），整值移动与枚举 payload 的检查仍在补（task-126）；非复制 + `Drop` 的目标与六个前置条件见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。

## 4. 工程可迁移优先于语言炫技

结论：互操作与迁移优先于语法炫技。

FFI 与 ABI 策略先于宏与反射，错误信息与迁移工具先于高级特性清单。

现状：包、链接、测试与 LSP 已可用。`ql doc` 与 `ql bench` 尚未提供，见[互操作设计](/design/interop)。

## 5. 约束要能解释

结论：每条限制都要能说清工程收益。

默认不可变为压低别名与竞态复杂度。共享可变状态需要容器，为数据竞争模型留稳定基础。公共 API 需显式签名，为阅读性与增量编译。解释不出收益的限制不进核心。

## 6. 诊断体验是语言特性的一部分

结论：诊断能力从架构层保证。

每个语义阶段保留稳定 span，诊断带结构化字段，LSP 与编译器共用语义数据库。

现状：`crates/ql-analysis` 是共用语义层，span 与标签已落地。跨阶段统一错误码未完成，目前只有 `resolve` 两处诊断带 `code`。

## 7. 分阶段成长，而不是一次性做满

结论：路线按 P0、P1、P2 划界。

- P0：语言骨架、LLVM IR 后端、C FFI、LSP 核心、标准库地基
- P1：Rust 互操作、并发模型、文档生成、测试与包管理增强
- P2：效果系统、宏、反射、C++ 深互操作

后端口径：`ql-codegen-llvm` 产出文本 LLVM IR，不链接 libLLVM。`obj`、`exe`、`dylib`、`staticlib` 由外部 `clang` 生成，见 `crates/ql-driver/src/toolchain.rs`。

现状：P0 主链路可用。P1 的 Rust 互操作只到 C ABI；并发模型（`go` + `scope` + 仿射 `Task[T]` + 固定栈 fiber）已形成最小闭环，S2 删除了 stackless `async`/`await`/`spawn` 表面。

## 8. 借鉴成熟语言，但不复制历史包袱

结论：学工程经验，不搬历史包袱。

向 Kotlin 学表达力与数据建模。
向 Go 学统一工具链与项目纪律。
向 TypeScript 学控制流收窄与编辑器体验。
逐条状态见[跨语言借鉴](/design/influences)。

不搬默认结构类型、魔法化 DSL 与弱错误约束。
