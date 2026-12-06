# 功能清单

> 最后同步：2026-12-02

这页是长期方向清单，不代表已经实现。当前能力只看 [当前支持基线](/roadmap/current-supported-surface)。

语言目标是自举。下面的 P0/P1/P2 都按“是否让自举更近”排序。判定标准与阶段拆分见 [自举路线图](/plans/2026-11-29-self-hosting-roadmap)。

## P0：当前必须做稳

- 编译链路：lexer、parser、HIR、resolve、typeck、MIR、LLVM backend。
- CLI：`ql check/fmt/mir/ownership/runtime/build/run/test/project` 和 `ql ffi header`。
- 项目系统：manifest、workspace、本地依赖、`qlang.lock`、`.qi` interface。
- stdlib：`std.core`、`std.option`、`std.result`、`std.array`、`std.test`、`std.string`、`std.io`、`std.memory`、`std.strconv`、`std.hashmap`。
- generics：真实 direct-call specialization、数组长度泛型、stdlib 下游 smoke。
- LSP：diagnostics、hover、definition、references、completion、semantic tokens、formatting、code actions、document symbols、workspace symbols、基础 hierarchy。
- 质量：parser/codegen/diagnostics/LSP/stdlib/project 回归和真实项目 smoke。
- 自举前置能力：前四项（整数常量归一化、位运算、窄整数与 `as`、指针与 `none`）已完成；堆分配与文件 I/O 也已落地（`examples/record-report` 是只用标准库写的 2803 行真实程序，实测于 2026-12-06）；字符串读写：`s[0]` 已可读（2026-12-05）、`s.len()` 需先 `use std.string.String.len` 导入方法、`a + b` 仍不被语言接受，只能用 `std.string` 的 `concat` 显式调用。

## P1：可用性扩面

- 完整 dependency-aware backend。
- 更完整 workspace diagnostics、references、rename、code actions。
- JSON 输出、CI、VSIX、release 分发。
- 文档生成、benchmark、profile 和多平台验证。
- C/Rust interop 的受控扩面。
- 自举档位 B0：stdlib 全用 Qlang 写，不再依赖 Rust 侧桥接。

## P2：后置能力

- registry、publish、version solving。
- 完整 trait solver、effect system、并发原语补齐（`std.chan`/`std.sync`/`std.atomic`、`spawn_blocking`，S4）。
- 宏、反射、复杂元编程。
- 直接全量 C++ 互操作。
- 非 LLVM 后端。
- 自举档位 B1 与 B2：前端自举与完全自举。

## 维护规则

- 这个文件只列方向，不写实现细节。
- 已实现能力必须同步到 [当前支持基线](/roadmap/current-supported-surface)。
- 新能力进入计划前，先明确测试入口和真实项目验证方式。
