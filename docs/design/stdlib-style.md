# 新一代 stdlib（stdlib2）API 风格约定

状态：M2 落地文档。上游设计见
[`docs/plans/2026-12-09-stdlib-architecture-design.md`](../plans/2026-12-09-stdlib-architecture-design.md)
§3、§6、§6.1；本文是 §6.1 的展开与 M2 实际落地的补充，**写新包/改公共 API 前先
读这一篇**。

## 1. 分层与硬规则

| 层 | 位置 | 规则 |
| --- | --- | --- |
| L2 | `stdlib2/packages/*` | 纯 Qlang；**除 `packages/host` 外不允许出现 `extern`**（`tools/stdlib2-gate.ps1` 第 (1) 项守门） |
| L1 | `crates/ql-runtime` | 并发引擎（ABI v1.5），M5 才由 `std.sync`/`std.chan`/`std.task`/`std.thread` 包一层 |
| L0 | `host/ql_host.c` | 平台差异全部收在 C 层的 `#if` 里；Qlang 只通过 `std.host` 的 wrapper 触碰 |

`std.host` 的 `src/lib.ql` 由 `host/abi-gen` 从 `host/abi/host-v1.abi` 生成，
不允许手改（门禁第 (6) 项比对生成物前缀）。生成物目前只有 extern 声明与 `Errno`
常量，**concrete wrapper** 是文件末尾的「M2 手写补层」，abi-gen 补上 wrapper 生成
后整段删除并重新生成。

## 2. 视图优先（view-first）

- 只读的参数用 `StringView`（`{*const U8, Int}`，16 字节，按值传），不要用
  `String` 或 `(指针, 长度)` 双参数各写一遍。
- 只有**产出新所有权**时才返回 `String`。
- 切片/子串一律返回视图：`slice` 只改指针与长度，零拷贝；越界用 `Option` 表达，
  不 `assert`、不 panic。
- 视图不拥有内存：没有 `Drop`、没有释放入口。构造入口（`StringView.from_raw`）
  的契约写在文档注释里，由调用方保证底层内存在视图生命周期内可读。

## 3. 错误统一

- 对外统一 `Result[T, Errno]`。`Errno` 定义在 `std.core`：M2 是 `Int` 的透明
  别名（**正**的 POSIX errno 值域，Windows 由 L0 映射到同一值域）；M3 视 ABI
  演进取 opaque，调用点不改。
- host ABI 的错误约定只有一条：返回 `Int`，`>= 0` 成功，`< 0` 为 `-errno`。
  换算只在 `std.core` 做一次（`errno_of_status` / `status_of_errno`），其他包
  不要自己写 `0 - status`。
- 内部热点路径（例如 `std.mem.copy_into`）允许返回裸 `Int` 的 `-errno`，但必须
  在函数文档里写明；对外新 API 一律 `Result`。
- 错误码常量（`ENOENT` 等）在 `std.core` 里镜像 `std.host` 的生成值，门禁第 (5)
  项逐条比对，防止两处漂移。

## 4. 资源即类型（resource-as-type）

- `File` / `Dir` / `Pipe` 这类持句柄的类型，用 `impl Drop` 在析构时关闭；不允许
  裸 fd 逃逸到调用方。
- 底层 `*_raw` 函数「不出包」——但**当前语言没有 `pub(crate)`**（`ql-ast` 的
  `Visibility` 只有 `Private` / `Public`）。M2 的替代约定：
  1. `*_raw` 写成**私有 `fn`**，只在本包内用；
  2. 需要在包外复用时，在包内提供一个安全包装（`pub fn`），文档写清契约；
  3. 代码注释里标 `（raw，不出包：语言暂无 pub(crate)）`，M3 若有 `pub(crate)`
     再收紧。
- M2 的 `std.mem.Block` **不实现 `Drop`**、也不提供 `Box[T]`：地址是 host ABI 的
  `Int` 表示，而语言的 `as` 不支持 Int → 指针（见 §9），给不出「看起来会自动
  释放」的所有权类型。宁可显式 `free`，也不提供假的所有权语义。

## 5. 无隐式全局

- 没有 env 缓存、没有 stdout 单例、没有全局 allocator 句柄。
- `out` 的函数直接写 fd 1；`env` 每次走 host 查询（M3 再谈缓存，且缓存必须以
  显式参数传入，不做进程级可变全局）。
- 常量只能是不可变的 `pub const`；`static` 不允许出现在 L2 包（M2 的 gate 未
  强制，但 review 要拦）。

## 6. panic、`unwrap` 与 `exit`

- L2 包**不提供会终止进程的原语**：旧 `std.option` 的 `unwrap`/`expect`、旧
  `std.result` 的 `unwrap_ok`/`expect_ok` 在 stdlib2 里全部删除。它们依赖
  host 的 `exit`，而 L2 包不允许 `extern`（§1），所以 panic 语义不进这一层。
- 需要终止的场景：调用方自己 `match`；或等 M3 的 `std.proc` 提供 `exit` 后，
  在 `std.proc` 里给 `unwrap_or_exit` 之类的**显式**入口，而不是在容器包里开
  extern 口子。
- 测试同理：测试文件自己不做早退，`main` 返回失败计数（0 = 通过）。

## 7. 文档注释规则

- 每个 `pub fn` / `pub struct` / `pub enum` / `pub const` / `pub type` 都要一行
  以上文档注释；**中文**写语义，不写「returns the value」式的同义反复。
- 文档注释必须回答：单位（字节 / 纳秒 / 字节数）、所有权（谁分配、谁释放）、
  越界或失败时的行为（`Option` / `Result` / 负状态码）、以及任何 `unsafe` 契约。
- 包根（`src/lib.ql` 顶部注释）必须写：包职责、平台矩阵、与旧包的行为差异、
  已知缺口（如果有）。
- 注释掉的代码不留：要么实现，要么进文档的「已知缺口」。

## 8. 命名与 API 形态

- 包名：`std.<包>`；目录名与包名末段一致（`stdlib2/packages/mem` → `std.mem`）。
- 函数用 `snake_case`，动词开头（`alloc`、`copy_into`、`unwrap_or`）；
  `Result` 版组合子沿用旧 stdlib 的名字（`map_ok`、`map_err`、`and_then_ok`），
  方便 M3 平移测试。
- 方法接收者：只读用 `&self`，原地修改用 `var self`，消费用 `move self`。
- 泛型只在容器/组合子上用（`Option[T]`、`Result[T, E]`、`Block` 的访问器）；
**禁止**为了「看起来通用」引入没有调用点的泛型形参。
- 零参数泛型函数**不可用**：语言没有显式类型参数（无 turbofish），`T` 无法在
  调用点推出。需要泛型的工具函数带一个「值见证参数」——见
  `std.mem.size_of(witness: T)`。

## 9. 平台矩阵

M2 六个包的平台支持（L0 = `host/ql_host.c` 的 `#if` 分支）：

| 包 | windows | linux | macos | bare | 说明 |
| --- | --- | --- | --- | --- | --- |
| `std.host` | ✓ | ✓ | ✓ | 需裸机 C 变体 | 唯一允许 `extern` 的包；符号与 errno 值域由 `host-v1.abi` 单源生成 |
| `std.core` | ✓ | ✓ | ✓ | ✓ | 纯 Qlang；平台常量在 `src/platform.qlh`，由 qlpp 展开（**当前未接线**，见 §10） |
| `std.option` | ✓ | ✓ | ✓ | ✓ | 纯 Qlang |
| `std.result` | ✓ | ✓ | ✓ | ✓ | 纯 Qlang |
| `std.math` | ✓ | ✓ | ✓ | ✓ | 纯 Qlang；M2 只有 `Int` 版本（无浮点字面量） |
| `std.mem` | ✓ | ✓ | ✓ | 需 host 的 alloc/realloc/free | 依赖 host 的 6 个符号；`Block` 的地址是 `Int` 表示 |

原则：**按能力分支，不按 OS 名分支**。`platform.qlh` 同时提供 OS 常量与能力
开关（`has_threads` / `has_filesystem` / `has_console`），包里判断能力而不是
`platform_is_windows`。

## 10. M2 已知缺口（写代码前先看）

1. **qlpp 未接进构建**：设计 §5.4 的 `qlang.toml: [package] preprocess = "qlpp"`
   开关在 `crates/ql-project` 的 `PackageManifest` 里还没有字段，`crates/` 里
   也没有依赖 `crates/qlpp` 的代码。所以 `std.core/src/platform.qlh` 目前只是
   「预处理源码」，`lib.ql` 不 `#include` 它——现在 include 会让编译器把
   `#ifdef` 当语法错误。
2. **host 运行库未接线**：`host/ql_host.c` 已存在，但 `ql` 的构建/链接里没有
   `qlh_*` 的引用。`std.host` / `std.mem` 的测试要能**运行**，得先做链接接线；
   在那之前它们只能当编译级用例（`ql build` / emit-ir）。
3. **Int → 指针不支持**：`as` 只允许整数↔整数、指针↔指针、指针→整数。host ABI
   的地址是 `Int`，所以 `std.mem` 拿不回 `*mut U8`，`Box[T]` 推迟（见 §4）。
4. **没有 `pub(crate)`**：见 §4 的替代约定。

## 11. 测试约定

- 每包 `tests/smoke.ql`，与旧 stdlib 的测试同构：文件里不写 `package`，以
  `use std.<pkg>.<item> as <alias>` 开头；`fn main() -> Int` 返回失败计数。
- 测试文件可以自己声明 `extern`（旧 stdlib 的惯例，例如调用 `exit` 做早退）；
  但 stdlib2 的 smoke 目前不这么做——L2 的零 extern 规则不约束测试，这样写只是
  为了让测试先能在纯 Qlang 环境里编译。
- 断言辅助统一叫 `check_int` / `check_bool`，相等返回 0，不等返回 1。
- 门禁：`tools/stdlib2-gate.ps1` 检查 API 结构（extern 位置、包清单、errno 镜像、
  生成物漂移）；行为回归在 M3 用 `ql test stdlib2` 平移旧测试。

## 12. 与旧 stdlib 的关系

旧 `stdlib/` 在 M6 之前保持冻结、可编译（只接受 bugfix）。stdlib2 的包在 M2–M5
期间通过 `--stdlib=next` 显式选用，不改默认。行为差异只允许两类：

1. **删掉的 panic 原语**（§6）：`unwrap` / `expect` / `unwrap_ok` / `expect_ok`；
2. **拆包**（§6）：数值函数从 `std.core` 移到 `std.math`。

除此之外，同名函数必须与旧包**逐字节同语义**（参数顺序、返回类型、边界行为），
M3 用「同一批输入 + 行为 diff 0」验收。
