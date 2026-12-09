# qlpp — Qlang 预处理器（M1）

把带预处理指令的 Qlang 源码展开成纯源码，同时产出「生成行 → 源文件/源行」的
JSON 源映射。`ql-frontend` 之后会直接调用本 crate 的库 API，把预处理结果喂给词法分析。

设计文档：`docs/plans/2026-12-09-stdlib-architecture-design.md` 的 §qlpp。

## 指令集（v1）

| 指令 | 说明 |
| --- | --- |
| `#include "path"` | 包含另一个文件；先相对被包含文件所在目录查找，再按 `-I` 顺序查找 |
| `#define NAME value` | 对象宏；`value` 可省略，省略时宏展开为空（`#ifdef NAME` 仍判定为已定义） |
| `#undef NAME` | 取消宏 |
| `#ifdef NAME` / `#ifndef NAME` | 宏是否已定义 |
| `#if <expr>` / `#elif <expr>` | 整数常量表达式，支持 `defined(NAME)`/`defined NAME`、`== != < <= > >=`、`&& \|\| !`、括号 |
| `#else` / `#endif` | 条件分支 |
| `#error "msg"` | 在活动分支里产生一条中文错误诊断 |
| `#pragma once` | 该文件只展开一次 |

- **只有对象宏**，没有函数宏；宏替换只发生在普通源码行（注释、字符串字面量里的
  宏名不会被替换），也不做递归展开（`#define A B` 后 `#define B 1`，`A` 仍是 `B`）。
- 未知指令、非法 `#if` 表达式、`#elif`/`#else`/`#endif` 不配对、循环包含、找不到
  头文件、宏重定义冲突都会产生**中文**诊断，一次收集完再统一返回。
- 被条件编译跳过的行里，只有条件指令本身会被解析（以维持嵌套计数），其他指令与
  普通代码都不会执行，也不会因 `#include`/`#error` 报错。

## 内置宏

只定义**当前生效**的平台/架构宏（值为 `1`），不生效的候选宏保持未定义：
这样 `#ifdef X` 与 `#if defined(X)` 的判定一致，`#if QLANG_PLATFORM_WINDOWS` 里的
未定义宏按 0 处理，同样可用。

| 组 | 取值 |
| --- | --- |
| 平台 | 当前平台一个：`QLANG_PLATFORM_WINDOWS/LINUX/MACOS/BARE`，别名为 `QLANG_OS_*`、`QL_OS_*` |
| 架构 | 当前架构一个：`QLANG_ARCH_X86_64/AARCH64`，别名为 `QL_ARCH_*`（未知架构时都未定义） |
| 裸机 | 仅裸机目标定义 `QLANG_TARGET_BARE`、`QL_TARGET_BARE` |
| 特性 | 非裸机目标定义 `QLANG_FEATURE_THREADS/FS/CONSOLE`、`QL_FEATURE_*` |
| 标识 | `QLANG`、`QL_PREPROCESSOR`（恒为 1） |

平台/架构的默认值取**编译 `qlpp` 的宿主**（`Platform::host()`/`Arch::host()`），
用 `Options::platform`/`Options::arch` 可以做跨平台测试。所有内置宏都可以用
`-D name=value`（库 API：`Options::defines`）覆盖。

### `__FILE__` / `__LINE__` 的选择

v1 **只在诊断里**给出精确的 `文件:行:列`，不把 `__FILE__`/`__LINE__` 展开进源码：
展开需要逐行扫描普通代码里的标识符，而且会破坏「一个物理行对应一行输出」的
行号约定（同一个 `__LINE__` 被替换成不同长度文本会让下游列号漂移）。
需要知道当前位置的场景（`#error`、找不到头文件、宏冲突）都由诊断携带源位置。
`__FILE__`/`__LINE__` 作为宏名时会被拒绝定义，避免和后续版本冲突。

## 输出约定

- **每个源文件物理行恰好对应一行输出**：指令行输出空行，被跳过的行输出空行，
  `#include` 行输出空行后紧接着插入被包含文件的输出。因此输出总行数 =
  入口文件行数 + 递归展开的各文件行数。
- 文本只做两件事：把宏替换成值、把 `\r\n` 归一化成 `\n`（并去掉文件头 BOM）。
  不做自动换行/缩进，方便下游把行号直接对回源映射。
- 文件末尾没有换行符时，输出同样不带末尾换行。

## 源映射格式

JSON 由 crate 手写（不依赖 serde_json）：

```json
{
  "version": 1,
  "generated": "src/main.ql",
  "mappings": [
    {"generatedLine": 1, "file": "src/main.ql", "line": 1},
    {"generatedLine": 2, "file": "include/a.qlh", "line": 1},
    {"generatedLine": 3, "file": "src/main.ql", "line": 2}
  ]
}
```

- `generated` 是入口文件的显示路径；`mappings` 每行一条，`generatedLine` 从 1 开始。
- `file` 路径统一用 `/` 分隔；入口/包含文件都尽量显示成相对当前工作目录的路径。
- 行号一律 1 基；`Preprocessed::origin_of(generated_line)` 是等价的库查询接口。

## 诊断

统一格式 `文件:行:列: 错误：中文消息`，例如：

```text
include/a.qlh:3:1: 错误：找不到头文件 "nope.qlh"，请检查相对路径或用 -I 指定搜索目录
```

一条诊断对应一个 `Diagnostic`；`preprocess_file`/`preprocess_str` 失败时返回
`Vec<Diagnostic>`（全部错误，而不是第一条）。

## 命令行

```text
qlpp <in.ql> [-I dir]... [--emit sourcemap|text|both] [-o out]
```

- `--emit text`（默认）：输出预处理文本；`-o` 缺省写 stdout。
- `--emit sourcemap`：只输出 JSON 源映射。
- `--emit both`：**必须**配合 `-o`，文本写到 `out`，源映射写到 `out.map`。
- 退出码：`0` 成功；`1` 预处理失败（含找不到入口文件，诊断在 stderr）；`2` 命令行用法错误（未知参数/取值、`--emit both` 缺 `-o` 等）。

## 库 API

```rust
use qlpp::{preprocess_file, Arch, Options, Platform};

let options = Options::default()
    .with_include_dir("stdlib/include")
    .with_define("FEATURE_X", "1")
    .with_platform(Platform::Bare)
    .with_arch(Arch::Aarch64);

match preprocess_file("src/main.ql", &options) {
    Ok(result) => {
        println!("{}", result.text);
        println!("{}", result.sourcemap.to_json());
    }
    Err(diagnostics) => {
        for diagnostic in diagnostics {
            eprintln!("{diagnostic}");
        }
    }
}
```

## 测试

```text
cargo test -p qlpp
```

单元测试覆盖解析、宏表、表达式求值、包含解析、源映射、条件嵌套与错误诊断；
`crates/qlpp/tests/cli.rs` 是真正跑二进制的集成测试。
