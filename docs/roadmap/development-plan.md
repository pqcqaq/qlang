# 开发计划

> 最后同步：2026-12-07

只记录当前开发顺序和可执行约束。不写日期承诺，不写流水账。

## 当前判断

- 语言目标是自举：用 Qlang 写 Qlang 编译器。判定标准和阶段拆解见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap)。
- 编译器、CLI、项目系统、LSP 和 stdlib 的地基已经在了。
- 瓶颈是语言表达力与生产可用性，不是重做骨架。
- 语言能力、stdlib、workspace、LSP、测试和分发要一起推进。所有切片按“是否让自举更近”排序。
- 每轮只交付一个可验证切片：代码、回归、文档、提交。

## 推进顺序

| 顺序 | 主题 | 目标 |
| --- | --- | --- |
| 1 | 项目可用性 | `ql project/check/build/run/test` 在真实本地 workspace 中稳定工作 |
| 2 | stdlib | 收口 21 个包的 public API，扩 downstream smoke |
| 3 | generics/backend | 补齐 generic monomorphization 和 dependency-aware backend |
| 4 | LSP/VSCode | 补齐真实 workspace 下的导航、补全、格式化、code action |
| 5 | 分发准备 | release、VSIX、CI、JSON 输出、安装文档 |
| 6 | 语言扩面 | 指针、堆、字符串、位运算、可增长集合等自举前置能力 |

顺序 1–4 是当前在做的。5 在后。6 现在前置到与 1–4 并行：它决定自举能否开工。

## 当前工作项

### CLI 模块化

- `ql-cli` 主入口已收口到命令分发。check、build、run、test、project 的 pipeline 已各自成模块。
- 内联测试已外置 101 个 `*_tests.rs`（实测于 2026-12-07）：`ql-cli` 94 个，`ql-diagnostics` 1 个、`ql-fmt` 2 个、`ql-lexer` 1 个、`ql-lsp` 1 个、`ql-parser` 1 个、`ql-runtime` 1 个。
- `crates/ql-cli/tests/` 有 217 个顶层集成测试文件，`crates/ql-lsp/tests/` 有 407 个（实测于 2026-12-07）。
- 还剩：继续拆 CLI 大边界，外置剩余内联测试。每次移动都必须行为不变，并跑真实 workspace smoke。

### build

- build 已分成 plan、pipeline、outputs、reporting、json report、single-source input、project execution。
- `--emit llvm-ir|asm|obj|exe|dylib|staticlib` 与 `--profile` 都有 CLI 回归。
- codegen 快照已按 LLVM IR、obj、executable、staticlib、dylib 分文件。
- 还剩：把 dependency-aware backend 从当前保守切片推到完整依赖闭包。

### run

- run 已分成 pipeline、targets、reporting、execution、project。
- 已覆盖单文件、package、workspace、`--package --target` 包内相对路径和 `--json`。
- 还剩：与 build 共用 selector 和 JSON failure 合同，减少两套路径分叉。

### test

- test 已分成 command、discovery、execution、pipeline、reporting。
- 已覆盖 package-under-test、direct dependency 和 local generic 三类桥接路径。
- 还剩：与 build/run 对齐 selector、profile 和 JSON failure 合同。
- `cargo test -p ql-cli --test executable_examples` 已绿：sync 148 例、并发 222 例逐个构建并运行（原 async 语料已迁移为 `go`/`Task[T]`，实测于 2026-12-07）；旧 async 表面已删除。
- `cargo test -p ql-cli --test ffi` 已绿：5 passed / 0 failed。此前那 2 例是 Windows + MinGW 上 `--emit dylib` 导出符号用 MSVC 语法、GNU ld 不认，现在导出改走 `<stem>.export.def` 模块定义文件（`crates/ql-driver/src/toolchain.rs:192`）。

### project

- project 的子命令已全部模块化：init、add/remove、add/remove-dependency、status、targets、graph、dependencies/dependents、lock、emit-interface。
- manifest、lockfile、`.qi` 和 artifact 写入走同目录临时文件替换加输出路径锁。
- 还剩：把 project pipeline 抽成 build/run/test 共享的一份。

### LSP

- 常驻请求已共享 workspace request context。diagnostics、semantic tokens、codeLens、documentLink、formatting、workspace/symbol 已拆成独立模块。
- `crates/ql-lsp/tests/` 有 423 个顶层请求级测试文件（实测于 2026-12-07）。
- 还剩：统一 workspace index/cache 生命周期，避免重复扫描；把 `crates/ql-lsp/src/backend/tests.rs` 的内联用例外置（23853 行）。

### stdlib

- 21 个包（`std.core`、`std.option`、`std.result`、`std.array`、`std.test`、`std.string`、`std.io`、`std.memory`、`std.strconv`、`std.hashmap`、`std.out`、`std.input`、`std.task`、`std.chan`、`std.atomic`、`std.thread`、`std.fs`、`std.sync`、`std.time`、`std.mmio`、`std.env`）和 `stdlib/examples/starter` 都在（实测于 2026-12-07：`stdlib/qlang.toml` 的 members 共 22 项，含 starter）。
- 新 API 必须用泛型和数组长度泛型表达，不新增固定 arity 包装。
- `ql test stdlib` 30 passed / 0 failed（实测于 2026-12-07），覆盖 21 个包加 `stdlib/examples/starter` 的测试文件；链接阶段自动定位/构建并链入 `libql_runtime.a`，不再需要显式 `--link-input`（该参数仍用于额外用户库与无源码发行包）。
- 自举档位 B0 要求 stdlib 不再依赖 Rust 侧桥接。这条决定 stdlib 的下一个边界：[自举路线图](/plans/2026-11-29-self-hosting-roadmap)。

### 自举前置能力

- 前四项已修（2026-11-29）：常量归一化、位运算、窄整数与 `as`、指针与 `none`，见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap) 的「已修的阻塞项」。
- 堆与文件 I/O 也已落地（2026-11-30 / 2026-12-02 实测）：堆是 `std.array` 的 `vec_*` 加 `std.memory` 的库级容器；文件 I/O 是 `std.io` 的 `File`（一个类型兼任拥有者与调用面，`&self` 方法 + `move self` 的 `close`，`impl Drop` 兜底；S4.5 起 `read`/`write` 单次 ≥64 KiB 走 worker 池让出，实测于 2026-12-07）。`examples/record-report` 已经只用标准库写出 2815 行的真实程序（`src/lib.ql`，`tests/smoke.ql` 另 360 行，实测于 2026-12-07）。字符串读写：`s[0]` 已可读（2026-12-05）、`s.len()` 需先 `use std.string.String.len` 导入方法、`a + b` 已可用（M4.1，2026-12-07）；库面是 `std.string` 的 10 个自由函数、50 个 `extend String` 方法、`StringView` 与 lex 原语（task-220，实测于 2026-12-07）。
- 每条都先在 `crates/ql-typeck` 与 `crates/ql-codegen-llvm` 落地，再进 stdlib。
- 完整判断、阻塞项清单与四阶段拆分见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap)。

### 2026-12-07 合并波次（已落地）

- 语言语义：M2-S3 跨包 trait 默认方法、M3 参数/字段默认值、M4.1 `String + String`、M4.2a/b 用户类型运算符协议（`op_add`…`op_ge`）、M6a 泛型/枚举 Drop glue、M6b1 丢弃临时值析构、M6b2 部分移动析构、M6c1 `Vec` 所有权、M6c2a for 循环消费 iterable、P2a/P2a.1 callable 16B `{ code, env }` 表示、patterns（或模式/整数范围/元组模式、struct 完整性检查、不可达 arm 警告）与 S1a–S1d 跨包泛型 Drop——均已落地（实测于 2026-12-07），入口见 [当前支持基线](/roadmap/current-supported-surface) 的「2026-12-07 合并波次」与 [阶段总览](/roadmap/phase-progress)。
- runtime/平台：S4.5 `File` 大 IO 协作化（ABI 不变）、ABI v1.6 worker 池大 `AsyncFile` 读（56 → 58 符号）、S5.1 runtime 拆分、S5.2 裸机端到端验收、S5.3b2 用户 `.ql` MMIO/ISR、S5.3b-MPU 栈守卫带——均已落地（实测于 2026-12-07）。
- stdlib：`std.string` lex 原语与 `StringView`（task-220）、`std.sync`/`std.fs`/`std.time`/`std.mmio` 四包在册，stdlib 合计 21 包 / 9067 行 / 373 个 `pub fn` = 209 自由 + 164 方法（实测于 2026-12-07）。

## 明确后置

- registry、publish、version solving
- 完整 generic monomorphization
- 完整 workspace-wide rename/refactor/index
- 更宽 runtime/Rust interop（并发模型已定型，见[并发模型（规范）](/design/concurrency)）
- 自动 prelude（自举所需的部分先行，其余后置）
- trait solver 与 effect system（自举档位 B0 之前不做）
- 多后端

## 代码整理规则

- 不新增 `foo3/foo4/foo5` 这类固定 arity API。先补泛型、数组初始化或可变参数等语言能力。
- compiler regression fixture 也守同一条：用 length-generic wrapper 加具体 caller 触发实例化。
- 不在 LSP 里复制语义规则。缺能力先补 `ql-analysis` query。
- 不把测试 fixture 写进生产路径。
- 大文件拆分必须行为不变，并用现有回归证明。
- 文档发现实现缺口时优先修实现。实现未落地时，文档必须写“未支持”。
- 每个 crate 的 `src/lib.rs` 是门面：`//!` crate 文档、`mod` 声明、`pub use` 白名单。实现放在按职责命名的私有子模块里，公共面由门面显式列出。
- 对外暴露的面只放跨 crate 真正要用的项。crate 内部互调的项目用 `pub(crate)`，不写成 `pub`。
