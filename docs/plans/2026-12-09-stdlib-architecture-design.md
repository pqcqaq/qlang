# 新 stdlib 架构设计：单 C 主机层 + ABI 单源 + 预处理 + 纯 Qlang 标准库

- 日期：2026-12-09
- 状态：设计稿（待决策 D1–D3 后进入 M1 原型）
- 涉及：`host/`（新）、`crates/ql-runtime`（保持）、`stdlib/`（下一代重写为 `stdlib2/`）、`tools/qlpp`（新工具）
- 关联：`docs/plans/2026-12-08-b2-stage2-plan.md`（自举前端不阻塞本设计）、`docs/design/standard-library.md`

## 0. TL;DR

把标准库拆成三层，每一层只干一件事：

1. **L0 主机层**：`host/ql_host.c` —— **一个 C 文件**，只实现 OS 原语（分配器、fd、文件系统、进程、时钟、随机数、环境变量、控制台）。平台差异（POSIX / Win32 / 裸机）全部在这个文件内部用 `#if` 收口。
2. **L1 并发引擎**：`crates/ql-runtime` 保持现状（fiber/调度器/chan/atomic/task 的 ABI v1.5）。它是**编译器运行时**，不是标准库；stdlib 只通过 `std.task` / `std.chan` 之类的薄 Qlang 包使用它。
3. **L2 标准库**：**纯 Qlang**，一行 extern 都没有。包内只调用 L0/L1 的 ABI，全部策略（格式化、错误模型、容器、路径语义）都写在 Qlang 里。

两个新工具消除样板：

- **ABI 单源** `host/abi/host-v1.abi`：一份声明式 ABI 清单，代码生成 `host/ql_host.h`、`stdlib2/packages/host/src/lib.ql`（extern + 安全 wrapper + errno 常量）和文档表格。**C 侧与 Qlang 侧永远不可能不同步**。
- **预处理器 `qlpp`**：给 Qlang 源码引入 `#include` / `#define` / `#ifdef` / `#if` 等最小指令集，用来消除「同一个 Win32 宽字符转换在 4 个包里各抄一遍」这类重复，并让平台分支只出现在一处；输出仍是**普通 Qlang**，自举前端不需要理解任何指令。

目标：stdlib 从 **15,363 行 / 64 文件 / 21 包**收敛到 **~9,000 行**，extern 块从 **15 个** 收敛到 **1 个生成的包**，Win32 UTF-16 转换从 4 处收敛到 host 内 1 处。

## 1. 现状实测（2026-12-09，HEAD `4b7cf0c2`）

| 指标 | 实测值 | 命令/说明 |
| --- | --- | --- |
| stdlib 规模 | 64 个 `.ql`，15,363 行，21 包 | `Get-ChildItem stdlib -Recurse -Filter *.ql` |
| stdlib 内 `extern "c"` 块 | 15 个，分布在 15 个包 | array/atomic/chan/env/fs/hashmap/in/io/memory/mmio/out/strconv/string/thread/time |
| 其中直接调 libc/Win32 的包 | 9 个（malloc/free/realloc/memcpy/_write/read/_wfopen/WideCharToMultiByte/GetCurrentDirectoryW…） | array hero: `vec_alloc` 直接 `realloc`；env/fs 各自写 `_wgetenv`/`_wfopen` |
| `ql-runtime`（Rust） | 10,127 行、58 个 `extern "C"` 符号 | io 10 / task 11 / chan 9 / thread 3 / atomic 11 / scope 3 / mmio 6 … |
| stdlib 引用的 `qlrt_*` 符号 | 48 个，仅 7 个包用 | atomic 11、chan 11、io 11、mmio 7、task 5、sync 3、thread 3 |
| Windows 宽字符/路径转换 | 至少 4 处重复（env、fs、io、time 各自的 `MultiByteToWideChar`/`WideCharToMultiByte` 封装） | 由 §2 的 extern 抽样可见 |

问题不在「能不能用」，而在四点：

1. **平台知识散落在 Qlang 里**：每个用到文件/环境变量/控制台的包都要自己写 `extern "c"`、自己处理 UTF-8↔UTF-16、自己定义错误码约定（有的返回 `-1`，有的返回长度，有的返回 Bool）。
2. **同一份 ABI 声明被抄 15 次**，且因为「跨包桥接不能转发 extern 声明」（`stdlib/packages/array/src/lib.ql:118` 的注释）被迫为每个符号手写一层 concrete wrapper —— 结构性样板。
3. **分配器约定不统一**：`std.array` 用 `realloc`、`std.memory` 用 `malloc/calloc/realloc/free`、`std.string` 用 `malloc`，三处各自直接绑 libc，换个分配器要改三处。
4. **自举成本**：Qlang 代码越接近「直接操作平台」，自举前端要正确编码的语义面越大；把平台面收进一个 C 文件、把语言面收进纯 Qlang，是对自举最有利的切分。

## 2. 目标与非目标

**目标**

- 新增/替换的 stdlib 源码里**没有 `extern "c"` 块**；所有 C 边界只在 `std.host` 一个生成包里。
- C 边界**只有一个实现文件**（`host/ql_host.c`），平台差异以 `#if` 内联，不拆多文件、不引入第三方库。
- ABI 有**机器可校验的单源**：C 头、Qlang 声明、文档表格、契约测试从同一份 `.abi` 生成。
- 预处理器只做「文本级最小集」，输出普通 Qlang；`qlpp` 自身可测试、可后来自举。
- 旧 stdlib 保持可编译可测试直到 M6 翻转，**双轨运行**，任何一步都可回退。

**非目标（本设计不做）**

- 不重写 L1 并发引擎（`ql-runtime` 保持 ABI v1.5；将来若重写，接口不变）。
- 不引入新的 Qlang 语法（预处理是编译前文本展开，语言本身不变）。
- 不做动态库/插件 ABI（宿主层是静态链接进可执行文件的 C 代码）。
- 不在本设计里改自举前端（B2 并行推进，互不影响）。

## 3. 目标架构

```
┌──────────────────────────────────────────────────────────────┐
│ L2  stdlib2/（纯 Qlang，零 extern）                          │
│   core mem str conv fmt out in io fs path env time proc rand │
│   math vec map option result sync atomic chan task thread    │
│     └── 只碰两个东西：std.host 的安全 wrapper；std.task 等   │
│         对 L1 引擎的既有包装（ABI v1.5 不变）                │
├──────────────────────────────────────────────────────────────┤
│ L1  crates/ql-runtime（Rust 并发引擎，现有 58 符号）         │
│   fiber / scheduler / scope / chan / atomic / task / thread  │
├──────────────────────────────────────────────────────────────┤
│ L0  host/ql_host.c（单文件 ~1000–1400 行）                   │
│   alloc  fd  stat  dir  proc  clock  entropy  env  console   │
│   POSIX / Win32 / bare 平台差异全部在本文件 #if 内           │
└──────────────────────────────────────────────────────────────┘
        ▲ 生成 ▲
  host/abi/host-v1.abi  ── qlpp abi-gen ──►  ql_host.h + stdlib2/packages/host/src/lib.ql + 文档表
```

**硬规则**

- L2 包**不允许**出现 `extern` 关键字（CI 用 `grep -r 'extern "c"' stdlib2` 守门，除 `packages/host`）。
- L0 **不拥有 Qlang 对象**：host 只读写调用方给的缓冲区；host 自己分配的内存只通过 `qlh_alloc/qlh_realloc/qlh_free` 三个入口分配与释放（内部就是 libc malloc/realloc/free，Windows 上统一走 CRT）。
- L0 的每个函数**只有一个错误约定**：返回 `Int`：`>= 0` 成功（fd/字节数/0），`< 0` 为 `-errno`（POSIX 风格，Windows 把 `GetLastError` 映射到同一套 errno 值域）。Qlang 侧统一封装成 `Result[T, Errno]`。
- 所有字符串/路径在 L0 边界上是 **UTF-8 + (ptr,len)**；Windows 的 UTF-16 转换只发生在 L0 内部。

## 4. ABI 单源：`host/abi/host-v1.abi`

### 4.1 DSL

每行一个函数，管道分隔；注释以 `#` 开头：

```
# name | ret | params | platforms | owner | doc
qlh_alloc      | i64  | size:i64                                  | all    | mem | 分配 size 字节，返回地址或 0
qlh_realloc    | i64  | ptr:i64, size:i64                         | all    | mem | 重新分配；ptr=0 等价 alloc
qlh_free       | void | ptr:i64                                   | all    | mem | 释放；ptr=0 安全
qlh_memcpy     | i64  | dst:i64, src:i64, size:i64                | all    | mem | 返回 dst
qlh_fd_open    | i64  | path:bytes, flags:i64                     | all    | io  | 返回 fd 或 -errno
qlh_fd_read    | i64  | fd:i64, buf:i64, size:i64                 | all    | io  | 返回读到的字节数/0 EOF/-errno
qlh_fd_write   | i64  | fd:i64, buf:i64, size:i64                 | all    | io  | 返回写入字节数/-errno
qlh_fd_close   | i64  | fd:i64                                    | all    | io  |
qlh_fd_seek    | i64  | fd:i64, offset:i64, whence:i64            | all    | io  |
qlh_fd_sync    | i64  | fd:i64                                    | all    | io  |
qlh_stat_size  | i64  | path:bytes                                | all    | fs  | 返回字节数 / -errno
qlh_stat_kind  | i64  | path:bytes                                | all    | fs  | 0=file 1=dir 2=other / -errno
qlh_dir_open   | i64  | path:bytes                                | all    | fs  | 返回迭代器句柄
qlh_dir_next   | i64  | handle:i64, name_buf:i64, cap:i64         | all    | fs  | >0 名字字节数；0 结束；-errno
qlh_dir_close  | i64  | handle:i64                                | all    | fs  |
qlh_remove     | i64  | path:bytes                                | all    | fs  |
qlh_rename     | i64  | from:bytes, to:bytes                      | all    | fs  |
qlh_mkdir      | i64  | path:bytes                                | all    | fs  |
qlh_getcwd     | i64  | buf:i64, cap:i64                          | all    | fs  |
qlh_spawn      | i64  | argv:i64, argc:i64                        | all    | proc| argv 为 UTF-8 指针数组；返回 pid 或 -errno
qlh_wait       | i64  | pid:i64                                   | all    | proc| 返回退出码或 -errno
qlh_exit       | void | code:i64                                  | all    | proc|
qlh_argv       | i64  | index:i64, buf:i64, cap:i64               | all    | proc| 返回 UTF-8 字节数/-errno
qlh_env_get    | i64  | name:bytes, buf:i64, cap:i64              | all    | env | >0 值字节数；-ENOENT 缺失
qlh_clock_ns   | i64  | kind:i64                                  | all    | time| 0=墙上 1=单调
qlh_sleep_ns   | i64  | ns:i64                                    | all    | time|
qlh_random     | i64  | buf:i64, size:i64                         | all    | rand|
qlh_console_write | i64 | fd:i64, buf:i64, size:i64                | all    | console |
```

类型映射：`i64→Int`，`void→void`，`bytes→*const U8 + Int`（生成 wrapper 时自动拆成两个参数），`buf→*mut U8 + cap` 同型，`i32/u16` 只出现在裸机平台变体里。

### 4.2 生成物（qlpp abi-gen）

- `host/ql_host.h`：声明 + 错误码注释 + `QLH_VERSION`。
- `stdlib2/packages/host/src/lib.ql`：
  - 顶部 `extern "c" { fn qlh_alloc(size: Int) -> Int ... }`（唯一允许 extern 的包）；
  - 每个符号一个 **concrete wrapper**：`pub fn alloc(size: Int) -> Int { return qlh_alloc(size) }` —— 解决「跨包桥接不能转发 extern」的结构性样板；
  - `Errno` 常量（`ENOENT = 2` 等，Windows 映射后同一套值域）。
- `docs/design/host-abi.md`：由同一份 DSL 渲染的人读表（CI `--check` 校验没有手改漂移）。
- `host/tests/c_host_contract.c`：C 侧契约测试（主机层每个函数至少一条 happy path + 一条错误路径）。

### 4.3 符号预算

v1 目标 **45–55 个符号**（上面示例已覆盖 70%）。`mmio` 的 6 个符号保留在 L0（裸机平台变体）。并发相关 48 个 `qlrt_*` 符号不进 L0，它们属于 L1，由 `std.task`/`std.chan`/`std.atomic`/`std.thread` 的仓位包继续使用。

## 5. 预处理器 `qlpp`

### 5.1 为什么需要

没有预处理器的现实是：每个包自己写 extern、自己写 `_WIN32` 分支、自己抄 UTF-16 转换。有了 host 层 + 生成包之后，剩下的 Qlang 层仍有两类重复：

- **平台分支**：`path` 的分隔符、`proc` 的 argv 编码、`time` 的时钟名；
- **可选能力**：`feature_threads` / `feature_fs` / `target_bare` 决定哪些函数存在。

用最小预处理器把它们收进「一处 `#if`」，比在每个函数里写运行时 `if os() == ...` 更干净（无运行期成本、无死代码、可被 IR 黄金对比）。

### 5.2 指令集 v1（刻意最小）

| 指令 | 语义 |
| --- | --- |
| `#include "path.qlh"` | 文本包含；只允许相对包根或 `host/`；`#pragma once` 去重 |
| `#define NAME value` | 仅对象式宏，value 为一行文本（数字/标识符/字符串字面量） |
| `#undef NAME` | 取消宏 |
| `#ifdef NAME` / `#ifndef NAME` / `#else` / `#endif` | 条件包含（可嵌套） |
| `#if defined(NAME) && VALUE > 0` | 整数表达式：`defined()`、`==/!=/</>/&&/\|\|/!`、十进制整数 |
| `#error "msg"` | 预处理期报错 |
| `#pragma once` | 头文件只包含一次 |

不做的（v2 再议）：函数式宏、`#include_next`、条件里的字符串比较、宏递归展开、`__LINE__`。

### 5.3 内建宏

`QL_OS_WINDOWS` / `QL_OS_LINUX` / `QL_OS_MACOS` / `QL_OS_BARE`、`QL_ARCH_X86_64` / `QL_ARCH_AARCH64`、`QL_TARGET_BARE`、`QL_FEATURE_THREADS` / `QL_FEATURE_FS` / `QL_FEATURE_CONSOLE`。由 `ql build --platform` 与目标探测自动定义，也可 `--define NAME=1` 覆盖（测试用）。

### 5.4 与构建管线的关系

```
qlang.toml: [package] preprocess = "qlpp"     # 包级开关；缺省关闭，旧包零影响
ql build → qlpp（仅对开启的包）→ target/preprocess/<pkg>/<rel>.ql → 现有前端
```

- `qlpp --check <file>`：单文件预处理 + 语法检查，报错定位到**源文件行号**（预处理期错误天然精确）。
- 输出包含行映射注释 `// qlpp: <源文件>:<行>`；v1 里编译诊断仍定位到生成文件，但错误行上方会带映射注释，`ql-cli` 在错误信息尾部附 `(from <源文件>:<行>)` 只需小改；完整 remap 留给 v2。
- `qlpp` 用 Rust 实现（`tools/qlpp`，约 600–900 行，含 30+ 单测），**不依赖 stdlib2**，因此不会形成循环；将来可整体用 Qlang 重写而不影响调用方。

## 6. 新一代 stdlib 目录与包

```
stdlib2/
  qlang.toml                      # 工作区（包清单）
  packages/
    host/                          # 生成：唯一允许 extern 的包（M1 冻结，不手写）
    core/                          # Int/Bool/比较/常量/Errno/String 基础视图
    mem/                           # Block、alloc/realloc/free、Box、size_of
    option/ result/
    str/                           # String、StringView、UTF-8 迭代、查找、切片视图
    conv/                          # 整数解析/格式化（原 strconv）
    fmt/                           # 格式化（原 out 的格式化部分抽离）
    out/ in/                       # 行/字节 IO，基于 fmt
    path/                          # 纯字符串路径（separator 由 #if 决定，不再各包各写）
    io/                            # File（持 fd + Drop）、BufReader、seek
    fs/                            # stat/dir/walk/remove/rename/mkdir
    env/ time/ proc/ rand/ math/
    vec/ map/                      # 原 array / hashmap
    sync/ atomic/ chan/ task/ thread/   # L1 的薄 Qlang 包装（ABI v1.5 不变）
    test/ mmio/
  tests/                           # 与旧 stdlib 同构：每包 tests/*.ql
```

### 6.1 API 风格约定（写进 `docs/design/stdlib-style.md`）

- **视图优先**：只读参数用 `StringView`（按值传 16B）而不是 `String`；返回新所有权时才返回 `String`。
- **错误统一**：对外 `Result[T, Errno]`；内部热点路径允许 `-errno` 裸 Int（记录在函数文档）。
- **资源即类型**：`File`/`Dir`/`Pipe` 是持句柄的类型，`impl Drop` 关闭；不允许裸 fd 逃逸（底层 `*_raw` 函数 `pub(crate)` 不出包）。
- **无隐式全局**：没有 env 缓存、没有 stdout 单例；`out` 的函数直接写 fd 1。
- **文档头**：每个 `pub fn` 一行文档注释 + 中文语义说明（沿用现行「代码审计/中文注释」要求）；包根写平台矩阵。

### 6.2 目标规模（估算）

| 层 | 当前 | 目标 |
| --- | --- | --- |
| 纯 Qlang 策略/容器/格式化 | 15,363 | ~8,000–9,500 |
| extern 块 | 15 个包 | 1 个生成包 |
| C 主机层 | 0（散在 qlrt Rust 10,127 + libc 调用点） | ~1,000–1,400 行 C |
| 预处理器 | 0 | ~700 行 Rust + 单测 |

## 7. 迁移计划（M0–M6）

每一步都是独立 PR、可回退；**旧 `stdlib/` 全程保留可编译**直到 M6。

| 阶段 | 内容 | 门禁（tester 单点编译） |
| --- | --- | --- |
| M0 | 冻结旧 stdlib（只接受 bugfix）；建 `stdlib2/` 空工作区 + `host/abi/host-v1.abi` 草案 + `qlpp` 骨架；CI 守门脚本（L2 禁 extern、abi 文档 --check） | 现有 13 道门全绿（基线不回归） |
| M1 | `host/ql_host.c` 全量实现（~50 符号）+ abi-gen + `std.host` 生成 + C 契约测试 + qlpp 预处理器单测 | host 契约测试 50/50；qlpp 35/35；旧门禁不变 |
| M2 | 纯函数包移植：core/mem/option/result/str/conv/fmt/math（最大的是 str/conv） | 每包三套回归（可执行 + IR gold + ui）+ 与旧包行为 diff 0（同一批输入） |
| M3 | OS 包移植：io/fs/path/env/time/proc/rand | 同 M2 + `ql test stdlib2` 41 例平移 + 平台矩阵（host win/linux） |
| M4 | out/in + examples 全量 + 文档 | `examples/` 全量 build+run（目标：本章程的 5 类示例）+ selfhost 12/12 |
| M5 | 并发包装层：sync/atomic/chan/task/thread 改为 stdlib2 薄包（ABI v1.5 不动） | 并发全家桶回归：`ql test stdlib` 41、runtime 144、exec 195/196 |
| M6 | 翻转默认：`qlang.toml` 默认 stdlib=next、B2 不动点门禁、删除旧 `stdlib/` 代码（保留 git 历史） | B2 S3 fixpoint（362 bricks 一致）+ 全部 13 道门 + 语料 919/3676 |

> **实施状态（2026-12-09，HEAD `0bdf9be6`）**
> - **M0 完成**：`stdlib/` 冻结策略生效；设计决议 D1（最小 L0：`qlh_*` 单文件 C 主机层 + `std.host` 生成绑定）、D2（ABI 单源 `host/abi/host-v1.abi`，42 符号/errno 表）、D3（旧 stdlib 全保留，`--stdlib=next` 并行）已由用户确认并落地。
> - **M1 完成**（`de4c1965`/`c40d652a`/`a739be87`/`d4f9f3bf`/`ba4a40b3`）：`host/ql_host.c` 42/42 符号 + C 契约测试；`crates/qlpp` 预处理器（指令集 v1、sourcemap、67 单测+5 CLI 集成、rustfmt/clippy）；`host/abi-gen` 生成器（`std.host` 211 行、53 测试、`--check` 接线）。
> - **M2 进行中**：`stdlib2/` 骨架（`84138d73`：host/core/mem/option/result/math 6 包 + `stdlib-style.md` + `tools/stdlib2-gate.ps1`）；M2b 切片在飞（conv/fmt、str）；每包 parse/emit-interface 验证由 tester 执行中。
> - 设计变更记录：L2 规则收紧为「**除 `std.host` 外零 extern**」；`option.unwrap/expect` 等终止语义不进 L2（由 M3 `std.proc` 承担）。
回退策略：M1–M5 期间 `--stdlib=next` 显式开关，默认仍是旧 stdlib；M6 前任何阶段出问题，删除开关即回退。M6 翻转 commit 单独一个、可 revert。

## 8. 与 B2/B3 的关系

- **不阻塞 B2**：自举前端只依赖语言子集；预处理发生在编译前，输出普通 Qlang；`qlpp` 是宿主工具（Rust），不进入自举产物。
- **M6 时机**：建议在 B2 S4（同源自举构建）之后、S5（默认前端决策）之前，这样「同一 stdlib 源码 + 两个前端」的不动点验证可以一次性覆盖新 stdlib。
- **B3（stdlib Rust→Qlang 移植）**：本设计把 B3 的一部分（io/fs/env 的 Rust → Qlang）提前到 M1–M3 以 host C 层形式落地；B3 剩余（regex/temporal/range 等）按原计划走。

## 9. 风险与备选方案

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 预处理器成为「半个语言」，自举前端/IDE 不认 | 诊断/跳转变差 | v1 指令集刻意最小；输出带行映射注释；v2 再补完整 remap；`qlpp --check` 提供精确预处理期诊断 |
| L0 C 层与 LLVM 后端 ABI 不匹配（Int=i64、指针宽度、结构体传参） | 运行期崩溃 | 只用标量参数（i64/指针），**不跨边界传结构体**；C 契约测试覆盖每个符号；裸机平台用独立 `#if` 变体 |
| 性能回退（Qlang 层多做一次封装） | IO 吞吐/启动 | 热点路径（read/write 大块）在 L0 用 `fread/fwrite` 语义的 `qlh_fd_read/write` 直接完成；Qlang 侧只做 errno→Result 映射；M2/M3 门禁含 512MiB IO 探针复测 |
| 双轨期间两套 stdlib 漂移 | 测试分叉 | 旧库冻结；新库测试从旧库 `tests/` 平移并加契约；M6 删除旧库 |
| qlpp 与 qlang.toml 包路径耦合 | 构建复杂度 | 预处理只在包级开关；生成物落 `target/preprocess` 不进源码树；qlang.toml 缺省关闭 |
| 77 行 C 代码引入平台 bug 面 | Windows/Linux 差异 | 平台矩阵 CI：Windows host + Linux host（WSL/容器）各跑 M1 契约测试与 M3 文件系统测试 |

备选（不推荐）：把 L1 并发引擎也下移进 C —— 工作量大（10K 行 Rust → C）、收益小（并发引擎不接触平台差异细节），且会破坏 ABI v1.5 的稳定性。保持 Rust 引擎、只统一 L0 平台层是更小的切面。

## 10. 开工建议

M1 可以拆成 3 个并行切片（沿用现行 worktree + tester 单点编译约定）：

1. **hostc**：`host/ql_host.c` + `host/abi/host-v1.abi` + `ql_host.h` 生成 + C 契约测试（写者零编译，tester 编译 C 与 ql）。
2. **qlpp**：`tools/qlpp`（词法/指令/条件/包含/`--check`/单测 35 条）+ `qlang.toml` 包级开关接线（写者写 Rust，tester cargo test）。
3. **abi-gen**：`qlpp abi-gen` 子命令 + `stdlib2/packages/host/src/lib.ql` 生成 + abi 文档 `--check`（依赖 1 的 DSL 定稿，可在 1 完成后接）。

预计 3–4 人日到 M1 完成（含 tester 验收），M2–M6 合计 12–16 人日。

## 11. 待决策

- **D1 预处理器粒度**：v1 只做「对象宏 + 条件 + 包含」（推荐，约 700 行 Rust、单测 35 条）还是直接上函数式宏（工作量 ×2.5，且会让自举前端/诊断更难）？
- **D2 ABI 单源格式**：声明式 `.abi`（推荐，能生成 C 头/Qlang/文档/契约测试四份）还是直接把 `ql_host.h` 当单源（少一个生成器，但 Qlang 侧仍要手写 extern）？
- **D3 并发引擎位置**：保持 `ql-runtime` Rust ABI v1.5（推荐）还是把引擎也下移进 C（统一但工作量 +10K 行、ABI 风险）？
- **D4 默认切换时机**：M6 放在 B2 S4 之后（推荐）还是与本设计并行直接替换？