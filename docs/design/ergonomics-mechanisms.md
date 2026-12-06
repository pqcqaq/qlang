# 人因机制缺口与编译器机制设计

> 目的：给 stdlib API 重塑排期用的设计依据。结论先行：stdlib 今天"难用"的主因**不是**函数少或命名差，而是六个语言机制缺失/不完整（M1–M6）。在这六个机制修好之前新增的 std 便利层，绝大多数会被机制落地后的正确形态推翻；因此本文先把机制做完，再一次性重塑 std。
>
> 审计对象：`F:\qlang`，main `cda4cc54`（任务基线 `4186f93f`，worktree `target/apidoc/wt` 分支 `stdlib-api-design`）。stdlib 现状：**19 个包、296 个 `pub fn`、0 个 `trait` 声明、1 个 `extend String`**（`stdlib/packages/**/lib.ql` 全量 grep，2026-12-07）。所有行号均在本仓库当前树上复核过；行为结论全部来自 `target/debug/ql.exe run <app>` 实测（探针在 `target/apidoc/probe/`，不进仓库）。

## 〇、机制总表

| ID | 机制 | 现状 | 阻塞的 std 体验 | 建议顺序 |
| --- | --- | --- | --- | --- |
| M1 | 方法自动发现（`use 类型` 即带其方法） | **部分落地**：内置类型（`String`）、包内 `impl`、跨包非泛型 struct 方法已可用；包别名/限定方法值、数组方法、泛型方法完整桥接仍缺 | `values.len()`、`option.unwrap_or(..)`、依赖包泛型容器方法、`std.string` 当模块用 | P2 |
| M2 | trait/接口（`Display`/`Error`/`Iterator`） | **声明+具体静态分发可用**；泛型约束分发（`[T: Trait]`）、依赖包 trait 默认方法、trait impl 给内置类型**不可用**；stdlib 无任何 trait | `println(任意值)`、错误统一、`for v in vec`、`map` 迭代 | P3（M2a）/P4（M2b） |
| M3 | 默认参/命名参 | **已落地（2026-12-07）**：命名参 + 默认参（函数/方法/关联函数/struct 字段）、调用点内联、`.qi` 记录、跨包桥接、泛型函数/泛型方法默认值、struct 缺省字段 ICE 已修；仍限制：默认值只能是调用方作用域可解析的表达式、函数值调用不带默认值、同一调用里位置实参与命名实参不可混用（既定规则） | `io.open(path, mode = Read)`、`atomic.load(order = SeqCst)`、去掉 `_with`/`_radix` 变体 | **P1（已完成机制；stdlib 归并为独立变更）** |
| M4 | 操作符与索引协议 | **全缺**：`+` 只接数值、比较只接数值/字符串、索引只接数组/元组、不能索引赋值、`for` 只接数组/元组/字符串 | `String + String`、`a < b`、`vec[i]`、`map[k] = v` | P6（依赖 M2a） |
| M5 | 捕获闭包 | **极窄**：无捕获=可用；捕获值仅限本函数内立即使用；逃逸捕获/`move` 闭包不支持，立即调用的捕获闭包**直接崩溃**（0xC0000005） | `array.any(\|x\| x > limit)`、`spawn(\|\| ..)`、`Once.do` | P4（可与 M2a 并行） |
| M6 | 泛型 Drop/容器析构 | **非泛型跨包 Drop 已落地**（`io.File`）；泛型 `Drop` 拒绝、枚举 drop glue 未做、容器/Box/锁全靠手写 `free` | `Vec`/`Map`/`Box`/`Mutex` 不泄漏、去掉 12 处 `free` 入口 | P5/P6（依赖 ownership） |

一句话判据：**只要 API 的正确形态需要"编译器替用户多做一步"（找方法、按接口分发、补默认值、解糖操作符、捕获环境、自动释放），就应该先修机制，而不是加一个 std wrapper。**

---

## 一、M1 方法自动发现

### 1.1 动机（证据）

用户反馈的"方法要逐个 `use 包.类型.方法`"今天**已经过时**，但只过时了一半：

已可用（实测）：

- `use std.string.String` 后 `text.len()` / `text.trim()` 直接可调，**不需要**逐个 import 方法（探针 `appA`，exit 5）。
- `use dep2.Counter` 后 `Counter { .. }.bumped(2)` 可调（探针 `pUserType`，exit 42）——跨包用户 struct 同样"导入类型即带方法"。
- `use std.string.String.len` 仍可只导入单个方法（探针 `appB`，exit 5）；桥接层有专门测试 `crates/ql-cli/src/dependency_bridge_builtin_method_forwarders_tests.rs` 的 `importing_a_builtin_type_imports_every_extend_method_of_it`。

仍不可用（实测）：

1. **数组/元组没有方法**：`use std.array.len` 后 `[1,2,3].len()` 报 `unknown member 'len' on type '[Int; 3]'`（探针 `appE`）。stdlib 的数组操作全是自由函数（`stdlib/packages/array/src/lib.ql:6` `len`、`:30` `contains`、`:42` `index_of` …），用户必须 `array.contains(values, 3)`，不能 `values.contains(3)`，也不能 `for v in values` 之外的点号链。根因：`extend` 的目标必须是具名类型，数组/元组无名义 item，`extend [T; N]` 没有语义。
2. **包别名 + 限定方法值不可用**：`use std.string as string` 后 `string.String.len(text)` 报 `LLVM IR backend foundation does not support imported value lowering yet: 'std.string' has no declaration in this module`（`crates/ql-codegen-llvm/src/emitter/mod.rs:4532`）。
3. **泛型依赖方法半套可见**：`use std.array.Vec` + `var v: Vec[Int] = Vec.new(8)` 后 `push/len/capacity/is_empty` 可用，但 `Vec.new(8)` 不写类型标注时报 `could not pick an instantiation for this direct call`（`crates/ql-codegen-llvm/src/emitter/mod.rs:3730`）。跨包泛型方法靠"把依赖源码里的 `impl[T]` 块镜像进消费方模块"实现（`crates/ql-cli/src/dependency_bridge_generic_method_forwarders.rs` 头注释），镜像不了的方法没有提示。
4. **未知成员无导入提示**：`ql run` 路径上报 `unknown member ... on type ...`（`crates/ql-typeck/src/typing.rs:4373`）后没有"是否忘了 `use 包.类型`"的 note；`crates/ql-analysis/src/unknown_member_hints.rs` 里的提示只服务 LSP/另一条诊断路径。
5. **解析方式不干净**：方法查找只扫**当前模块**的 `impl`/`extend` 项（`crates/ql-typeck/src/typing.rs:4665` `select_method_target`），所以每个消费方都要靠桥接把方法"拼"进自己的模块——`.qi` 只记录 `impl`/`extend` 里的 `pub` 方法（`crates/ql-project/src/render.rs:218-269`、`:289-313`），`pub` 之外的、默认方法、泛型镜像都得走特殊通道。这是"能用但会漏"的结构性原因。

### 1.2 语义/语法草图

- 规则：`use PKG.TYPE` 导入该类型的**全部固有方法**（同包 `impl` + 各包 `extend`，均限 `pub`）；`use PKG.TYPE.METHOD` 只导入单个方法值；`use PKG as alias` 后 `alias.TYPE.METHOD(x)` 与 `alias.TYPE.method_value` 必须可解析（值/类型两个命名空间都要走 import 解析）。
- 内置复合类型（数组、元组、指针、`StringView`）允许 `extend [T; N] { fn len(self) -> Int }`，或等价地允许 `impl [T; N]`（二选一，倾向 `extend`，因为它不改名义类型）。方法集合进入 `.qi` 时按"目标类型形态"记录，消费方按结构匹配。
- 方法解析改为**接口驱动**：typeck 在 `select_method_target` 里除本模块 item 外，查询 import graph 里每个包的接口方法表；跨包命中后直接生成外部调用，而不是依赖 CLI 把源码拼进消费方模块。桥接层（`dependency_bridge_*`）降级为"老 `.qi` 兼容层"，最终删除。
- 未知成员诊断追加候选：按方法名查所有已导入包 + 未导入但 stdlib 里有该方法的包，输出 `` did you mean `use std.array.len`? `` / `` `use std.string.String` brings this method ``。

### 1.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| parser | `crates/ql-parser/src/parser/item.rs:319-356`（`extend`/`impl` 目标解析） | 允许 `extend [T; N]` / `extend (A, B)` 目标；类型位置解析复用现有 `TypeExpr`（数组/元组已有） |
| typeck | `crates/ql-typeck/src/typing.rs:4665` `select_method_target`；`:4319`/`:4373` 未知成员 | 解析 import graph 的接口方法表；方法候选排序/歧义诊断；为内置复合类型做结构匹配 |
| `.qi` | `crates/ql-project/src/render.rs:218-269`/`:289-313`；`crates/ql-project/src/interface_visibility.rs` | 接口记录所有 `pub` 方法与目标类型形态（含数组/元组形态、泛型约束）；未知成员提示需要接口侧反查索引 |
| 桥接 | `crates/ql-cli/src/dependency_bridge_{builtin_method,public_method,generic_method,drop}_forwarders.rs`、`dependency_bridge_public_type_renames.rs`、`dependency_generic_bridge/*` | 解析改为接口驱动后，这些桥接应逐步删除；过渡期保持行为不变 |
| codegen | `crates/ql-codegen-llvm/src/emitter/mod.rs:4532`（导入值 lowering）、`:3730`（实例选择） | 支持 `alias.TYPE.method` 形式的外部方法值；直接调用走符号名而非镜像源码 |
| LSP | `crates/ql-lsp/src/backend.rs`（hover/completion 用 `.qi`） | completion 要能列出"未导入包里的可用方法" |

### 1.4 工作量

**M（3–4 周）**。拆分：接口方法表与 import graph 解析（typeck + ql-project）~8 人日；内置复合类型 extend（parser+typeck+codegen 的 receiver 形态）~5 人日；泛型方法直调（去掉镜像/源码拼接路径）~5 人日；诊断提示 ~2 人日；回归/迁移 ~5 人日。涉及 crate：`ql-parser`、`ql-typeck`、`ql-project`、`ql-cli`、`ql-codegen-llvm`、`ql-analysis`。

### 1.5 风险

- **歧义**：两个包给同一类型加同名方法 → 需要确定性优先级（本包 > 直接依赖 > stdlib）或报错，否则静默选错。建议"同名即报错，要求限定写法"，与 Rust 一致。
- `.qi` 格式变更需要版本号/兼容读；旧 `.qi` 缺少方法表时要能回落桥接。
- 泛型方法的接口记录与单态化交互（`monomorphization.md` 已定"消费方单态化"）需同步。
- 删除桥接时的行为等价性：现有桥接有大量 golden 测试（`crates/ql-cli/tests/project_interface.rs` 等），必须先双跑。

### 1.6 回归矩阵

| 能力 | 现状 | 目标 | 覆盖测试 |
| --- | --- | --- | --- |
| `use std.string.String` + `text.len()` | ✅ | 保持 | `dependency_bridge_builtin_method_forwarders_tests.rs` |
| `use PKG.TYPE.method` 单方法导入 | ✅ | 保持 | 同上 |
| `use 包 as alias` + `alias.TYPE.method(x)` | ❌ | ✅ | 新增 codegen/cli 用例 |
| `[T; N]` / `(A, B)` 上 extend 方法 | ❌（无 extend） | ✅ | 新增 parser/typeck/codegen 用例 |
| 跨包 `impl[T]` 方法（`Vec.push/len/at`） | 部分（镜像） | ✅ 直调 | `crates/ql-cli/tests/project_interface.rs`、泛型桥 golden |
| 未知成员提示含 `use` 候选 | ❌（run 路径） | ✅ | `crates/ql-analysis/tests` + CLI 诊断 golden |
| 老 `.qi`（无方法表）兼容 | ✅ | ✅（只读回落） | 版本兼容用例 |

### 1.7 验收信号

`use std.string as string; string.String.len(text)` 通过；`[1,2,3].len()` 通过（stdlib 加 `extend [T; N]` 后）；`Vec.new(8)` 在 `let v: Vec[Int]` 上下文自动选实例；未知成员诊断含候选 import 列表。

---

## 二、M2 trait/接口（`Display` / `Error` / `Iterator`）

### 2.1 动机（证据）

stdlib 里 **0 个 `trait` 声明**，所有抽象靠具体类型 + 自由函数，用户拿不到"按能力编程"：

- **打印**：`std.out` 提供 8 个分类型入口——`print_int:358`、`print_line_int:365`、`print_bool:371`、`print_line_bool:378`、`print_hex:386`、`print_line_hex:393`、`print_line:403`、`write_line:160`。用户打印自己的 struct 只能手拼 `out.Line`（`out/src/lib.ql:436-517`）。没有 `Display`，`println(vec)` 不可能有正确形态。
- **错误**：错误用裸 `Int` 码 + 每个包自己的枚举（`IoError:88`、`FsError:46`、`ParseError:38`、`MapError:16`、`CapacityError:36`），每个手写 `code()`（`io:101-105`、`fs:60`、`strconv:46`、`hashmap:20`、`string:40`）。`std.result` 的泛型映射直接把错误类型写死成 `Int`：`map_ok[T, U](value: Result[T, Int], ..) -> Result[U, Int]`（`result/src/lib.ql:55`，`and_then_ok` 同 `:69`）——没有 `Error` trait，错误无法统一。
- **迭代**：`for` 只接数组/元组/`String`（`crates/ql-typeck/src/typing.rs:6833` `iterable_item_ty`；`:6878` `cannot iterate over a value of type`）。`Vec`、`MapIntInt`、`StringView` 都不可 `for`，用户只能手写 `var i = 0; while i < v.len() { .. }`。
- trait 本身**半成品**（实测）：
  - 同包 `trait` + `impl` + **具体类型上直接调用**可工作：`trait Score { fn score(self) -> Int }` + `impl Score for Counter` → exit 7（探针 `traitBodylessConcrete`）；默认方法体 + 空 impl → exit 7/1（`traitDefaultOverride` 返回默认值）。
  - **泛型约束分发失败**：`fn show[T: Named](v: T) -> Int { v.name() }` → `LLVM IR backend foundation only supports receiver methods with a concrete impl/extend target type`（`crates/ql-codegen-llvm/src/emitter/mod.rs:1452`，探针 `traitDefault`/`traitSameFile`）。
  - **依赖包 trait 默认方法直接编译失败**：依赖包内 `pub trait Named { fn name(self) -> Int { return 1 } }` 作为库构建时报同一条错（探针 `dep5`）。原因：`.qi` 的 trait 只存签名不存方法体（`crates/ql-project/src/render.rs:203-216`），依赖侧 lower 默认方法时没有具体 impl 目标。
  - **trait impl 不能给内置类型**：`impl Doubled for Int` 后 `21.doubled()` 报 `unknown member 'doubled' on type 'Int'`（探针 `traitBuiltin`）。
  - 跨包**无默认方法**的 trait + 本地类型 impl + 直接调用**可以**（探针 `appCrossTrait` exit 5）——所以缺的是"带默认方法/泛型分发"那两块。

### 2.2 语义/语法草图

- 标准 trait 以普通 Qlang 源码放在 stdlib（`std.core` 或新 `std.traits`）：
  - `trait Display { fn fmt(&self) -> String }`；`println`/`out.print[T: Display](value: T)` 一处实现，`impl Display for Int/Bool/String/StringView`，用户 `impl Display for MyType` 自动获得打印能力。
  - `trait Error { fn message(&self) -> String; fn code(&self) -> Int }`；`Result[T, E: Error]` 可 `?` 跨错误转换（`?` 已在用，见 `io/src/lib.ql:339`），`out`/`in`/测试失败信息统一。
  - `trait Iterator { type Item; fn next(var self) -> Option[Item] }` 或简化 `trait Iterator[T] { fn next(var self) -> Option[T] }`；`for item in x` 解糖为 `next()` 循环，`Vec`/`Map`/`StringView`/`Line` 实现。
- trait 只做**静态分发**（`dyn` 不做），泛型参数单态化时把 `[T: Display]` 的调用点替换为具体 impl 方法。
- 允许 `impl Trait for 内置类型`（`Int`、`String`、`[T; N]`），否则 `Display for Int` 无法落地。
- trait 默认方法体必须能跨包：`.qi` 记录默认方法体（或记录"有默认体"并在消费方从依赖源码取），依赖包单独构建不能因为"没有 impl 目标"而失败。

### 2.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| parser | `crates/ql-parser/src/parser/item.rs:280-307` | 已支持 trait 声明/方法/默认体；补 supertrait、关联类型二选一（建议先不做关联类型，用 `trait Iterator[T]`） |
| typeck | `crates/ql-typeck/src/trait_impls.rs`、`typing.rs` 泛型约束求解 | 约束求解已能查上界（`type-system.md`）；需要"trait 方法调用在 `[T: X]` 下解析到 X 的方法"、impl 完整性检查、内置类型 impl 注册 |
| MIR | `crates/ql-mir/src/lower.rs`（泛型实参替换） | 单态化时把 trait 方法调用替换为具体实现（含默认方法复制），当前 codegen 直接拒绝（`emitter/mod.rs:1452`）需要前置到 MIR 或做成 codegen 可解析的形式 |
| codegen | `crates/ql-codegen-llvm/src/emitter/mod.rs:1452`；`crates/ql-codegen-llvm/src/renderer/mod.rs`（方法签名表） | 接受单态化后的具体 receiver；生成 trait 默认方法实现；`.qi` 导入的 trait 声明参与分发 |
| `.qi` | `crates/ql-project/src/render.rs:203-216` | trait 记录默认方法体/标记；impl 记录协议方法；跨包默认方法可被消费方复制（过渡期沿用 `crates/ql-cli/src/trait_default_method_forwarders.rs` 的思路，但必须支持无 impl 目标的库构建） |
| 桥接 | `crates/ql-cli/src/trait_default_method_forwarders.rs`、`dependency_bridge_drop_forwarders.rs` | 默认方法复制规则扩展到库包构建；与 M6 Drop 的 trait 通道对齐（`Drop` 已特殊处理，见 `render.rs:224-232`） |
| 诊断 | `crates/ql-diagnostics`、`crates/ql-typeck/src/trait_impls.rs` | trait 未实现/方法缺失/歧义的可执行诊断 |

### 2.4 工作量

**XL（6–10 周）**，必须分两刀：

- **M2a（trait 可用，3–5 周）**：泛型约束静态分发（MIR 替换 + codegen 接受）、依赖包默认方法、内置类型 impl、`Display`/`Error` 两个标准 trait + stdlib 实现。含 typeck 约束求解/impl 选择 ~8 人日、MIR/codegen ~10 人日、`.qi`/桥接 ~5 人日、stdlib 落地与测试 ~7 人日。
- **M2b（Iterator + `for` 解糖，3–4 周）**：`trait Iterator[T]`、`for` 的 iterable 解析改为 trait 查询（`typing.rs:6833`/`:6878`）、标准容器的 `Iterator` 实现、与 `?`/`break`/`continue`/drop 的交互。

### 2.5 风险

- `for` 从"语法内建三类型"改成 trait 查询是大语义改动，影响 `duplicates.rs:308`、borrowck、MIR 循环 lowering、以及所有现有 `for` 用例（先保留内建三类型作为 fallback，再切 trait）。
- trait 泛型分发与单态化代码膨胀、编译期开销；默认方法在多包的复制可能导致"同一 trait 方法两份实现"——必须以符号名去重。
- `Drop` 已是编译器已知 trait 名（`crates/ql-typeck/src/drop_impl.rs`），新增标准 trait 解析时不要与之冲突。
- `.qi` 默认方法体的记录方式一旦定错，后续改格式代价大（建议先 spike）。

### 2.6 回归矩阵

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 同包 trait + 具体调用 | ✅ | 保持 |
| `[T: Trait]` 泛型调用 | ❌ codegen 拒绝 | ✅ 单态化替换 |
| 依赖包 trait 默认方法 | ❌ 库构建失败 | ✅ `.qi`/源码取体 |
| `impl Trait for 内置类型` | ❌ unknown member | ✅ 注册并参与分发 |
| `Display` 打印任意实现类型 | ❌ | ✅ `println` |
| `Result[T, E: Error]` + `?` 转换 | ❌ `Int` 写死 | ✅ |
| `for` over `Vec`/`Map`/`StringView` | ❌ | ✅（M2b） |
| 现有 `for array/tuple/String` | ✅ | ✅ 不回归 |

### 2.7 验收信号

`println(42)`、`println(my_struct)`（实现 `Display`）编译并输出同一入口；`fn find[T: Display](v: T) -> String` 可写；依赖包导出带默认方法的 trait 能被消费方实现并直接调用；`for v in vec` 输出元素（M2b）。

---

## 三、M3 默认参/命名参

### 3.1 动机（证据）

- **命名参已落地**：`fn shift(value: Int, delta: Int)` 调 `shift(delta: 2, value: 40)` → 42；方法命名参 `c.bumped(by: 2)` → 42（探针 `pNamed`）。解析在 `crates/ql-parser/src/parser/expr.rs:476-486`（`CallArg::Named`）。
- ~~**默认参完全缺**~~：2026-12-07 已补——parser 的 `parse_params` 有 `=` 分支，函数/方法/关联函数参数都能带默认值（见 §3.8 实施记录）。
- **stdlib 到处是"默认值缺失"的手工变体**：
  - `std.atomic`：`load_with(order)`（`:149`）、`store_with`（`:159`）、`fetch_add_with`（`:169`）、`compare_exchange_with`（`:185`）——`_with` 就是默认参的替身。
  - `std.strconv`：`format_int_radix(value, radix)`（`:119`）vs `format_int`（`:153`）；`parse_int_radix`（`:263`）vs `parse_int`（`:272`）——radix=10 的默认值缺失逼出两套入口。
  - `std.io`：`open(path, mode)`（`:282`）必须显式传 `OpenMode`；`seek(offset, from)`（`:224`）必须显式传 `SeekFrom`。
  - `std.hashmap`：`map_new(capacity)`（`:197`）没有默认容量。
- **struct 字段默认值**：typeck 接受（`crates/ql-typeck/tests/typing.rs:1458` `accepts_struct_literals_that_use_default_fields`）；此前 codegen 直接 **ICE**（`crates/ql-codegen-llvm/src/renderer/mod.rs:5954` panic `"prepared struct aggregate ... should provide every declared field"`），2026-12-07 已修复，struct 字面量缺省字段正常补值。

### 3.2 语义/语法草图

- `fn open(path: String, mode: OpenMode = OpenMode.Read) -> Result[File, IoError]`；调用 `open(path: "a.txt")` 或 `open(path: "a.txt", mode: OpenMode.Write)`。
- 默认值表达式求值点：**调用方**（callee 侧签名只存默认值描述）。首期只允许**常量/枚举变体/字面量/`none`**（编译期可表示），避免"默认值引用前序参数"的复杂性；后续再扩。
- 与命名参组合：缺省参数按位置/名字混合填充；禁止"跳过的参数后面再跟位置实参"（报错）。
- struct 字面量缺省字段 = 同样的默认值机制（打通 `renderer/mod.rs:5954` 的 panic）。
- `.qi` 必须记录每个参数的默认值表达式（用于跨包调用），接口格式版本 +1。

### 3.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| parser | `crates/ql-parser/src/parser/item.rs:557` `parse_params`；`:606` `parse_field_list` | `Param` 增加 `default: Option<Expr>`；参数列表复用字段列表的 `allow_default` 逻辑 |
| AST | `crates/ql-ast`（`Param`） | 新字段 + 格式化/打印（`ql-fmt`） |
| typeck | `crates/ql-typeck/src/typing.rs` 调用检查；`duplicates.rs` | 缺省参数计数/命名匹配；默认值类型校验；struct 字面量缺省字段补全（已有部分 path） |
| MIR | `crates/ql-mir/src/lower.rs` 调用 lowering | 在 call 点把默认值表达式 lower 成实参（或生成 shim），保持被调方签名不含默认值 |
| codegen | `crates/ql-codegen-llvm/src/renderer/mod.rs:5954`（struct 聚合）、调用点 | 修复 struct 缺省字段 ICE；调用点实参补齐后不需要后端感知 |
| `.qi` | `crates/ql-project/src/render.rs`（`render_function_signature`） | 记录参数默认值；跨包调用方/store 版本兼容 |
| 桥接 | `crates/ql-cli/src/dependency_bridge_*_forwarders.rs` | forwarder 签名带默认值（或桥接在消费方展开默认值） |

### 3.4 工作量

**M（2–3 周）**：parser+AST+fmt 3 人日；typeck/调用检查 4 人日；MIR/codegen（含 struct ICE）4 人日；`.qi`+桥接 4 人日；回归 3 人日。

### 3.5 风险

- `.qi` 兼容：旧接口无默认值，必须能读；新增默认值后消费方不能把旧 `.qi` 当"省略参数"（需要版本判定）。
- 默认值求值语义（调用方 vs 被调方）若选错，后续很难改；建议明确写进文档并加 golden 测试。
- 与 trait 方法/泛型方法的交互：`[T: X]` 的默认参数类型检查在单态化前。
- `ql-fmt`/LSP 签名帮助必须同步，否则编辑器体验倒退。

### 3.6 回归矩阵

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 命名实参（函数/方法） | ✅ | 保持 |
| 默认参（函数/方法/关联函数） | ✅ | 保持 |
| 默认参跨包 `.qi` | ✅（含泛型函数/泛型方法） | 保持 |
| struct 字面量缺省字段 | ✅（ICE 已修） | 保持 |
| `ql-fmt` 输出 | — | 保持/同步 |
| 现有 `_with`/`_radix` API | ✅ | 可保留，标 deprecated（阶段0 不删） |

### 3.7 验收信号

`io.open("x")` 省略 mode 可编译（stdlib 签名未改，机制本身已可表达 `mode: OpenMode = OpenMode.Read`）；`atomic.load(order: 1)` 与 `atomic.load()` 同一入口；`parse_int(text, radix: 16)` 形态可写；struct `Config { port: 9 }` 不再 ICE；跨包调用带默认参经 `.qi` 正确补值。

### 3.8 实施记录（2026-12-07）

机制分片提交在分支 `m3-default-params`（worktree `target/m3/wt`，基于 main `3bd2125f`）：

- parser/AST（`20114b17`）：`Param::Regular` 增加 `default: Option<Expr>` 与 `name_span`；`parse_params` 支持 `name: Ty = expr`；struct 字段默认值沿用 `parse_field_list(allow_default)`；enum struct 变体同理（`7bfae0f6`）。
- typeck（`8ca14b61`）：省略的实参按声明序/名字落位并校验默认值类型；默认值表达式在**调用方**作用域解析（与 §3.2 选择一致）。
- MIR（`ed81fcb0`）：调用点把省略的默认值内联成**命名实参**（`CallArgument { name: Some(..) }`），codegen 按名字落位；方法接收者不在 `args` 里，单独排在实参首位，不参与计数；struct 字面量缺省字段同样在调用点内联。
- `.qi`（`2f69118e`）：函数参数与 struct/enum 字段默认值以源码表达式写入接口；旧 `.qi` 没有默认值段时视为"无默认值"（向后兼容，先写降级读取再写新格式）。
- 跨包桥接（`98a15dee`）：带默认值的依赖函数在消费方渲染成保留默认值的真函数（`const` 可调用值没有默认值概念）；ABI/extern 声明与依赖侧 export wrapper 一律不带默认值；泛型函数/泛型方法经 specialization 保留默认值（调用点实参排序允许省略带默认值的尾部/中间形参）。
- codegen：修复 struct 缺省字段的 `renderer/mod.rs:5954` ICE。
- `ql-fmt`：参数/字段默认值输出已有；补了 enum struct 变体字段默认值。

证据：`ramdon_tests/executable_examples/121_sync_default_params.ql`（exit 121）、`crates/ql-mir/tests/default_arguments.rs`、`crates/ql-cli/tests/project_run_dependency_default_arguments.rs`、`crates/ql-project/tests/render_defaults.rs`、`crates/ql-fmt/src/lib_tests.rs`。

已知边界（有意暂缓，不是半成品）：
- 默认值必须是调用方作用域可解析的表达式（字面量/枚举变体/可解析常量）；跨包默认值不能引用依赖包的私有名字。
- 函数值调用（`let f: fn(Int) -> Int = plus; f()`）不携带默认值，仍按 arity 拒绝。
- 同一调用内位置实参与命名实参不可混用（`f(1, c: 3)` 报错，`f(a: 1, c: 3)` 可以）——这是 M3 之前的既定规则，本次未放开。
- stdlib 未改（`_with`/`_radix` 归并留给 stdlib 重塑的独立变更）。

---

## 四、M4 操作符与索引协议

### 4.1 动机（证据）

- `+` 只接数值：`"a" + "b"` → `binary operator '+' expects numeric operands, found 'String' and 'String'`（`crates/ql-typeck/src/typing.rs:5875`），并附手动提示"call the `concat` method instead"（`:5889`）。这是把"语言缺操作符协议"翻译成"用户去记方法名"的典型。
- 比较只接数值/字符串：struct `<` → `comparison operator '<' expects compatible numeric or string operands`（`typing.rs:5987`）；但 struct `==` 走**结构化比较**（探针 `pOps`：`Pair{1,2} == Pair{1,2}` 返回 1）——即等值有内建、大小没有，语义不一致。
- 索引只接数组/元组：`p[0]`（用户 struct）与 `Vec[Int][0]` 都报 `indexing is not supported on type ...; only arrays and tuples are indexable`（`typing.rs:2879`）；String 只能读字节 `s[0]`。
- 不能索引赋值：`s[0] = 104` → `assignment through indexing is not supported yet; only tuple literal-index projections and array projections can be assigned`（`typing.rs:6146`）。
- 不可迭代：`for item in Vec` / `for item in Boxed` → `cannot iterate over a value of type ...`（`typing.rs:6878`，iterable 判定在 `:6833`）。注意"迭代"既需要 M2b 的 Iterator，也牵涉 M4 的"用户类型参与语言内建协议"；本文把 `for` 归 M2b，索引归 M4。
- stdlib 的用户可见代价：`Vec.at`/`String.byte_at`/`MapIntInt` 取值都要 `.unwrap`（`array:197`、`string:897`、`hashmap:503`），`map_insert` 返回 `Result[Bool, MapError]`（`hashmap:460`），用户写不出 `m[k]`；`string` 只有 `set_byte`（`string:870`）、没有 `s[i] = b`；`array` 的 `at` 返回 `Option` 迫使调用方处理。
- cast 也没有 `as`/`From`（`string_concatenation` 测试相邻的数值转换靠 `UInt`/`Int` 函数，未见操作符），这一项暂不纳入 M4，避免范围膨胀。

### 4.2 语义/语法草图

- 内建操作符 → trait 方法解糖（静态分发，依赖 M2）：
  - `a + b` → `Add.add(a, b)`；`-`/`*`/`/`/`%` 同理；`==`/`!=` → `PartialEq.eq/ne`；`<`/`<=`/`>`/`>=` → `Ord.cmp`（或直接 `PartialOrd`）。
  - 首期只给**用户类型 + `String`** 实现，数值内建保持不变（避免重写所有数值语义）。
  - `String + String` 直接映射到 `String.concat`（`string/src/lib.ql:945`），`+=` 需要 `AddAssign`（可暂缓）。
- 索引 → `Index[Idx]`/`IndexMut[Idx]`：
  - `v[i]` 读 → `Index.index(&v, i) -> Output`（或直接返回引用/值，取决于语言是否有引用返回；当前只有 `&self`/`&mut` 参数，没有引用返回 → **首期 `index` 返回值**，拷贝语义下 `Vec[T]` 元素读取会退化为复制；配合 M6/ownership 再升级）。
  - `v[i] = x` 写 → `IndexMut.index_mut(var v, i) -> *mut T` 或内建 place 写。这是 M4 的硬骨头：需要 MIR 的 place 模型（当前赋值目标只支持局部/字段/数组投影）。
- 顺序：先 `Add`/`PartialEq`/`Ord`（纯 typeck+codegen 调用），后 `Index`/`IndexMut`（需要 MIR place + drop-through-index），最后 `String` 的 `+`/索引（依赖 `String` 所有权方案，M6/ownership）。

> **实测订正（2026-12-07，M4.1 落地）**：`String + String` 没有按本节的解糖方案实施。实测单文件模式下 `String` 方法不可见（`unknown member`），`+` 又必须无 import 可用，所以它走**编译器内建 lowering**：typeck 直接判 `String` → MIR `Rvalue::StringConcat` → codegen `malloc(total_len)` + 两次 `memcpy`（空结果 `malloc(1)`、分配失败退化成空串），语义唯一真源是 stdlib `concat_text`；`String.concat` 作为普通库方法保留，两者不再等价映射。`==`/`!=` 继续内建结构/内容相等，不改为 `PartialEq.eq/ne`；用户类型协议、`Index` 只读仍属 M4.2 未实现。`+=`（`AddAssign`）也未落地，等 M6 P2 的非 Copy `String`/析构，当前 `a += b` 仍是语法错误。细节与证据见 `operator-overloading.md` §2.4、§5.2。

### 4.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| typeck | `typing.rs:5875`（二元算术）、`:5987`（比较）、`:2879`（索引）、`:6146`（索引赋值） | 先查内建类型，再查 `impl Trait for 类型`，最后报错；错误信息带"实现 `Add` 即可支持 `+`" |
| parser | 无（操作符/索引语法已存在） | — |
| MIR | `crates/ql-mir/src/lower.rs`（place lowering、赋值、drop） | 索引读/写的 place 化；`v[i] = x` 旧值析构 |
| codegen | `crates/ql-codegen-llvm/src/emitter/mod.rs:3101-3201`、`:4865`（算术）、`renderer/mod.rs:6540` | 解糖后生成方法调用；索引访问用 place/gep |
| `.qi` | `render.rs`（impl 协议方法） | 跨包操作符 impl 需要接口记录 |
| borrowck | `crates/ql-borrowck/src/analyze.rs` | 索引写与借用检查交互（`&self` 读 + `var self` 写的冲突） |

### 4.4 工作量

**XL（4–6 周）**，且强依赖 M2a 与 MIR place 能力：

- `Add`/`PartialEq`/`Ord` + `String + String`：2–3 周（M2a 完成后）。
- `Index`/`IndexMut` + place 模型：3–5 周（含 MIR/codegen/borrowck），风险最高。
- 数值操作符保持不变，不做统一重构（否则牵动所有 codegen 测试）。

### 4.5 风险

- `Index` 返回"值"与"引用"的语义选择会影响容器效率与所有权；若 M6 的 ownership 未定，容易做错方向 → 建议 `Index` 首期只读返回值 + 明确的文档警告。
- 结构化 `==` 与 `PartialEq` 冲突：已有 struct 相等内建，引入 trait 后必须决定"内建优先还是 trait 优先"，否则语义分叉。
- 解糖位置（typeck 还是 MIR）若选错，trait 方法调用/单态化会重复实现。
- 数值与用户类型的混合（`Int + MyType`）需要类型驱动选择，容易与字面量推断冲突。

### 4.6 回归矩阵

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 数值 `+ - * / %`/比较 | ✅ | ✅ 不回归 |
| `String + String` | ❌（提示 concat） | ✅（M2a 后） |
| 用户类型 `<`/`==`（trait） | 部分（`==` 结构化） | ✅ 统一 |
| `Vec[i]` 读/写 | ❌ | ✅（M4 后段） |
| `Map[k]` | ❌ | ✅（M4 后段 + 泛型 Map） |
| `s[i]`/`s[i] = b` | 只读字节 | M6/ownership 后再定 |
| 结构相等现有用例 | ✅ | ✅ 保持 |

### 4.7 验收信号

`"a" + "b"` 通过；用户类型实现 `Add` 后 `a + b` 通过、实现 `Ord` 后 `a < b` 通过；`vec[0]` 与 `vec[0] = 1` 在 `Vec[Int]` 上通过且旧值析构正确；`map[k]` 可用（依赖泛型 Map）。

---

## 五、M5 捕获闭包

### 5.1 动机（证据）

- 解析已支持闭包（`crates/ql-parser/src/parser/expr.rs:311-348`；`CallArg::Named` 相邻）。后端支持面（**2026-12-07 更新，M5 P0/P1 已落地**）：
  - 捕获不可变标量局部绑定或**函数参数**，且闭包只在定义函数内被直接调用：`let n = 5; let add = (x: Int) => x + n; add(37)` → 42（探针 `cLocalCall`）；闭包字面量**立即调用** `((x: Int) => x + n)(37)` → 42（探针 `cDirect`，旧版是崩溃）。
  - **逃逸捕获给明确诊断**：捕获闭包作实参、作返回值、进数组/结构体、循环内逃逸 → `capturing_closure_diagnostic` 的文案（`crates/ql-codegen-llvm/src/emitter/closures.rs`），不再生成 `call null`。
  - **`move` 闭包 / 捕获可变绑定给明确诊断**：`cannot lower this capturing closure yet: ... `move` closures and closures that capture mutable or pattern-bound locals are not supported yet`。
  - **立即调用崩溃已修复**：旧版 `((x: Int) => x + n)(37)` → exit `-1073741819`；现在返回 42，未满足白名单的捕获闭包值在 codegen 前被明确拒绝。
- stdlib 被迫绕开闭包：
  - `array.any/all/sort` 接收函数指针 `(T) -> Bool` / `(T, T) -> Bool`（`array/src/lib.ql:63`、`:72`、`:93`），**不能捕获比较配置**，用户只能写顶层函数 + 全局/参数传值。
  - `task.spawn_blocking(function: (*mut U8) -> Void, env: *mut U8)`（`task/src/lib.ql:48`）——手动把环境和函数拆开，就是"没有捕获闭包"的替身。
  - `sync.Once.do(action: () -> Void)`（`sync/src/lib.ql:343`）同样只能接无捕获回调。
  - `option.map/and_then/filter`（`option:45/52/59`）、`result.map_ok/map_err`（`result:55/62`）全部接函数指针，链式处理只能无捕获。

### 5.2 语义/语法草图

- 闭包值类型升级为"函数 + 环境"（fat pointer 或结构化闭包类型）；先支持**按值捕获不可变/可复制局部**，再支持 `move`。
- `move ||` 捕获语义：把 upvar 移入闭包，闭包可逃逸、可跨函数/跨任务；非 `move` 捕获只允许在同一函数内使用（现状），但"传参给同函数内的调用"应合法（现状连这个都拒绝）。
- 闭包可自动强制为函数指针（无捕获时），使现有 `(T) -> Bool` API 继续可用。
- 支持 `array.any(|v| v > limit)`、`spawn(move || ...)`、`Once.do(move || ...)`、`vec.map(|x| x * 2)`（后者依赖 M2b Iterator）。
- 修复立即调用崩溃：闭包构造后立即 `call` 必须走与"变量调用"相同的 lowering 路径。

### 5.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| parser | `crates/ql-parser/src/parser/expr.rs:311-348` | `move` 关键字；闭包参数标注已有 |
| AST/HIR | `crates/ql-ast`、`crates/ql-hir` | 闭包捕获模式（by-ref/by-move）；upvar 列表 |
| typeck | 闭包类型/调用检查 | 捕获变量的类型/可变性；闭包→函数指针强转；逃逸判定与现有 borrowck 对齐 |
| MIR | `crates/ql-mir/src/lower.rs` 闭包 lifting | 生成环境 struct + 捕获字段；`move` 是移动语义，非 `move` 是借用/复制 |
| codegen | `crates/ql-codegen-llvm/src/emitter/closures.rs:86`、`:342`（限制点）；`callable_values` | 闭包调用 ABI：环境指针 + 函数指针；立即调用；函数指针强转 |
| borrowck | `crates/ql-borrowck/src/analyze.rs` | 捕获借用与逃逸检查（否则 move 闭包 soundness 崩） |
| `.qi` | `render.rs` | 闭包类型出现在签名时（现有 `(A) -> B`）需要接口可表达；跨包传递闭包暂缓 |

### 5.4 工作量

**L（3–5 周）**：parser/AST 1 人日；typeck/捕获检查 5 人日；MIR lifting 6 人日；codegen ABI 8 人日；borrowck 与回归 5 人日；崩溃修复 2 人日。可与 M2a 并行（都动 codegen，需协调同一批 emitter 测试）。**2026-12-07 进展**：P0（崩溃止血 + 诊断）与 P1①（立即调用特化）+ D3（放宽捕获参数）已落地，44 探针矩阵 7 行改善、0 回归；P1②（同函数 `g(f)` 特化）与 P2/P3 未动。

### 5.5 风险

- 捕获与现有 `move self`/局部移动检查的交互（`destructors.md`/`ownership.md` 的 move 规则），做错会产生 use-after-move。
- 闭包→函数指针强转规则一旦宽松，LLVM ABI 可能不稳定（thunk 生成）。
- 与 task/线程的 Send/Sync 语义（当前没有）——闭包跨线程必须先有"可发送性"规则，否则只是把 bug 藏起来。
- 现有 `callable_values` 测试就是限制清单，改限制要同步更新（并删除"narrow subset"错误文案）。

### 5.6 回归矩阵

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 无捕获闭包 → 函数指针 | ✅ | ✅ |
| 捕获闭包同函数内立即使用 | ✅ | ✅ |
| 捕获闭包作为实参传出 | ❌（明确诊断） | ✅（同函数/跨函数） |
| `move` 闭包 | ❌（明确诊断） | ✅ |
| 立即调用捕获闭包 | ✅（不再崩溃） | ✅ |
| `array.any/all/sort` 捕获 | ❌（明确诊断） | ✅（API 不变，闭包可用） |
| `task.spawn_blocking` 简化 | ❌ | ✅（后续可加 `spawn(move || ..)`） |
| 现有无捕获 API 用例 | ✅ | ✅ 不回归 |

### 5.7 验收信号

`((x: Int) => x + n)(37)` 返回正确值而非崩溃（**2026-12-07 已达成**）；捕获函数参数的闭包（`p05`）返回正确值；`array.any(values, (v) => v > limit)` 仍报明确诊断（P2）；`let f = move || n + 1; f()` 仍报明确诊断（P3）；无捕获闭包赋给 `(Int) -> Int` 变量后传参通过。

---

## 六、M6 泛型 Drop/容器析构

### 6.1 动机（证据）

- 非泛型 Drop 已跨包落地：`io.File` 的 `impl Drop for File`（`stdlib/packages/io/src/lib.ql:162-168`）在依赖包中生效，用户 `let f = open(..)` 不写 close 也会释放；`.qi` 特殊记录非 `pub` 的 drop 方法（`crates/ql-project/src/render.rs:218-269` 的 `is_destructor_impl` 分支），桥接有 `crates/ql-cli/src/dependency_bridge_drop_forwarders.rs`。这是可复用的地基。
- **泛型 Drop 明确拒绝**：`impl[T] Drop for Holder[T]` → `generic 'Drop' implementations are not supported yet: 'impl[T] Drop for ...' has no monomorphized destructor`（`crates/ql-typeck/src/drop_impl.rs:370`，探针 `genericDrop`）。
- **枚举不析构**：`crates/ql-mir/src/lower.rs:3068-3072` 注释明确"an enum is not destroyed at scope exit ... drop glue cannot walk the payload ... trade-off until enum drop glue exists"；于是 `Option[String]`、`Result[Vec, E]` 这类负载不会被释放。
- **容器全靠手写 `free`**：`Vec.free(move self)`（`array:290`）、`MapIntInt.free`（`hashmap:621`）、`AtomicInt/AtomicBool/AtomicPtr.free`（`atomic:196/247/286`）、`chan.free`（`chan:143`）、`WaitGroup/Semaphore/Mutex/Once.free`（`sync:199/258/304/365`）、`memory.box_release`（`memory:233`）、`block_release`（`memory:251`）；`String` 可复制、靠 `free_string` 手动释放（`io:520`、`fs:263` 各一份）。
- 后果：用户把 `Vec`/`Map`/锁传给另一个函数就泄漏；`Option[String]` 解包后忘记 free 就泄漏；`free` 入口 12 个，每个包一套，和"Drop 是语言事实"的目标（见 `destructors.md`）冲突。

### 6.2 语义/语法草图

- 允许 `impl[T] Drop for Vec[T]`，按**单态化实例**生成析构函数（`Vec[Int]` 与 `Vec[String]` 各一份），destructor 表按具体类型解析（`crates/ql-codegen-llvm/src/layout.rs` 的 `SignatureTable::destructor_for` 已有按类型名查找的机制）。
- 枚举 drop glue：按 tag 分支析构 live variant 的负载（MIR 里按 tag 建 switch，每个 variant 调对应字段析构）。
- 容器/句柄一律 `impl Drop`：`Vec`/`Map`/`Box`/`Block`/`chan`/`Mutex`/`Semaphore`/`WaitGroup`/`Once`/`Line`；删除用户可见的 `free`/`release`/`close_file`/`free_string`（保留为 deprecated 过渡）。
- `String` 所有权：当前 `String` 可复制、运行期 fail-closed 闸门（`docs/design/ownership.md`）；完整 Drop 依赖 ownership P2（String 转非复制 + 移动语义）。**M6 的容器 Drop 可以先用"元素可复制/无 drop"的约束落地**（例如 `Vec[T]` 只在 `T: 无 drop` 时可复制），等 ownership 落地再放开。
- `Mutex.lock()` 返回 `MutexGuard`（Drop 释放）：需要泛型 struct + Drop + 借用/生命周期语义；若借用模型暂不支持，先做 `with_lock(|v| ..)` 这类高阶层（但仍需闭包 M5）。

### 6.3 编译器触点

| 层 | 位置 | 要做什么 |
| --- | --- | --- |
| typeck | `crates/ql-typeck/src/drop_impl.rs:370`（泛型拒绝）、`:295/:387/:456`（一致性检查） | 允许 `impl[T] Drop`（drop glue table 按单态化实例记录）；检查返回类型/重复实现 |
| MIR | `crates/ql-mir/src/lower.rs:3068-3072`（枚举不析构）；`module.rs:111/245`（drop glue 表） | 枚举 drop glue；按实例记录析构目标；容器元素析构 |
| 单态化 | `crates/ql-mir` + `crates/ql-codegen-llvm/src/layout.rs`（`destructor_for`） | 每个实例生成/复用析构函数；跨包实例也要有符号 |
| codegen | `crates/ql-codegen-llvm/src/renderer/mod.rs`（drop glue 渲染）、`emitter/mod.rs:806/879`（析构签名收集） | 生成按 tag 的枚举析构；实例化析构函数 |
| `.qi` | `render.rs:218-269`（Drop 记录） | 泛型 impl 的 Drop 记录（`impl[T] Drop for Vec[T]`），消费方桥接 |
| 桥接 | `crates/ql-cli/src/dependency_bridge_drop_forwarders.rs` | 泛型 Drop forwarder（按消费方实例生成） |
| ownership | `docs/design/ownership.md` P2（String 非复制/Drop） | M6 后半程依赖；接口先按"可复制"兼容 |

### 6.4 工作量

**XL（5–8 周，含 ownership 联动）**：泛型 Drop 单态化 2 周；枚举 drop glue 1–2 周；容器/锁 Drop 与 stdlib 迁移 2 周；ownership P2（String 非复制 + 移动）本身是另一条大线（`ownership.md`），M6 的"去 free"必须在它之后完成。

> 本节是 M6 的原始计划；**细化设计与实测缺口见 `docs/design/destructor-mechanism.md`**（2026-12-07 基线 `f6ad76b6`，62 个探针）。其中两处与本节的描述不同：① `module.rs:111/245` 并不存在独立的「drop glue 表」，实际是 per-local `CleanupKind::Drop` + codegen 按类型渲染；② 工作量拆细为 M6a 11–15 人日 + M6b 8–11 人日 + M6c 10–15 人日，排期约束（M6a 后于 M2、M6b 后于 M1、M6c 后于 ownership P2）也写在那份文档 §七。

### 6.5 风险

- 析构顺序/临时值析构/重赋值旧值释放（`destructors.md` 的 G7 未决项）会随泛型 Drop 一起暴露。
- 枚举 drop glue 与 move/borrowck 的交互（按 tag 分支析构需要 MIR 知道 payload 是否已移动）。
- `String` 所有权切换是 **breaking** 的：所有 stdlib 调用点、examples、桥接都要改；必须与 `ownership.md` 的 P2 排期一致，不能在本任务里偷跑。
- 自举（selfhosting）代码大量用 `Vec`/`String`，泛型 Drop 一旦默认生效，性能与 ABI 变化需基准。

### 6.6 回归矩阵

| 能力 | 现状 | 目标 |
| --- | --- | --- |
| 非泛型跨包 `impl Drop`（`io.File`） | ✅ | ✅ 保持 |
| `impl[T] Drop` | ❌ 拒绝 | ✅ 按实例 |
| 枚举负载析构 | ❌ | ✅（`Option[String]` 等） |
| `Vec`/`Map` 自动释放 | ❌ 手 free | ✅（去 free） |
| `Box`/`Block` 自动释放 | ❌ 手 release | ✅ |
| 锁/信号量自动释放 | ❌ 手 free | ✅（M6 后段） |
| `String` 复制语义 | ✅（可复制） | P2 后非复制（breaking，另行排期） |
| `ql test stdlib` 24 项 | ✅ | ✅ 不回归 |

### 6.7 验收信号

`impl[T] Drop for Vec[T]` 通过且 `Vec[String]` 的元素字符串在作用域退出时释放；`Option[String]` 离开作用域后无泄漏；stdlib 用户代码不再需要调 `free`/`release`（`io.File` 已是范例）；`ql mir` 中容器局部带 `drop_flag` 与 `run_cleanup`。

---

## 七、机制 → API 依赖表

"✅"=机制落地后该 API 有正确形态；"⏸"=机制未落地前应暂缓新增 std 便利层。

| std 诉求 | 依赖机制 | 现状能做的替代 | 结论 |
| --- | --- | --- | --- |
| `out.println("{}", value)` / `Display` | M2a | 8 个分类型 `print_*`（`out:358-403`） | ✅ M2a 后做；⏸ 现在别加泛型 print |
| `Error` 统一 + `?` 跨错误转换 | M2a | 每包手写 `code()` 与匹配（`io:101`、`fs:60`…） | ✅ M2a 后做 |
| `Result[T, E]` 泛型错误 | M2a + 单态化 | `map_ok` 写死 `E=Int`（`result:55`） | ✅ M2a 后做 |
| `for v in vec` / `map.iter()` | M2b | 手写 `while i < len` | ✅ M2b 后做；⏸ 现在加 `iter()` 也没法 for |
| `option.unwrap_or(..)` 等方法 | M1 | `std.option.unwrap_or(v, 0)` 自由函数（`option:24`） | ✅ M1 完成后做；⏸ 现在加方法只有部分可见 |
| `values.len()` 数组方法 | M1（内置复合类型 extend） | `std.array.len(values)`（`array:6`） | ✅ M1 后做 |
| `use std.string as string` 模块式调用 | M1（导入解析） | 逐包 `use 类型` | ✅ M1 后做 |
| `String + String` | M4（`Add`） | `concat`（`string:945`） | ✅ M4 后做；⏸ 现在别加 `+=` 糖 |
| `vec[i]` / `map[k]` / `s[i] = b` | M4（`Index/IndexMut`） | `at`/`get` + `if let`（`array:197`、`hashmap:503`） | ✅ M4 后段做；⏸ 现在别加 `get_mut` 之类 |
| `io.open(path)` 默认 mode | M3 | 显式 `OpenMode`（`io:282`、`:141`） | ✅ M3 后做；⏸ 现在别加 `open_read`/`open_write` 变体 |
| `atomic.load(order = SeqCst)` | M3 | `load_with`（`atomic:149`） | ✅ M3 后做 |
| `parse_int(text, radix = 10)` | M3 | `parse_int`/`parse_int_radix`（`strconv:263/272`） | ✅ M3 后做 |
| `Vec`/`Map`/`Box`/`Mutex` 自动释放 | M6（+ownership P2） | 手 `free`（12 处） | ✅ M6 后做；⏸ 现在别加更多 `free_*` |
| `spawn(move || ..)` / 捕获式 `any` | M5 | `spawn_blocking(fn, env)`（`task:48`） | ✅ M5 后做 |
| 泛型 `Map[K, V]` | 单态化（已有）+ M1/M2b/M6 | 只有 `MapIntInt`（`hashmap:109`） | ✅ 依赖多个机制；⏸ 现在别加 `Map` 壳子 |
| 未知成员提示 | M1 | 无 | ✅ small win，可随 M1 一起做 |

---

## 八、实施顺序与并行策略

依赖关系（"→"=先决）：**M3 独立且最便宜；M1 与 M5 可并行；M2a → M4 操作符；M2a → M2b；M6 ← ownership P2**。

| 阶段 | 内容 | 周期 | 并行 | 交付判据 |
| --- | --- | --- | --- | --- |
| **P1** | M3 默认参/命名参补全 + struct 字段默认值 ICE 修复 + `.qi` 记录 | 2–3 周 | 与 P2 后半并行 | `io.open`/`atomic.load`/`parse_int(radix)` 单入口；跨包默认值 |
| **P2** | M1 完成：接口驱动方法解析、包别名、内置复合类型 extend、未知成员提示、删桥接（过渡） | 3–4 周 | 可与 P1 并行（不同文件面） | `values.len()`、`alias.TYPE.method`、泛型方法直调 |
| **P3** | M2a：泛型约束分发 + 依赖包 trait 默认方法 + 内置类型 impl + `Display`/`Error` | 3–5 周 | 可与 P2 并行但 MIR/codegen 冲突需协调 | `println(任意 Display)`、`Result[T, E]`、跨包 trait 默认方法 |
| **P4** | M5：逃逸/`move` 闭包 + 立即调用崩溃修复 + fn-ptr 强转 | 3–5 周 | 与 P3 并行（closures.rs 与 emitter 大部分独立） | `array.any(|v| ..)`、`spawn(move || ..)` |
| **P5** | M2b：`Iterator` + `for` 解糖 | 3–4 周 | 依赖 P3 | `for v in vec`/`map` |
| **P6** | M4 前段：`Add`/`PartialEq`/`Ord` + `String + String` | 2–3 周 | 依赖 P3 | `"a" + "b"`、用户类型 `<` |
| **P7** | M6 前段：泛型 Drop + 枚举 drop glue + 容器 Drop（不依赖 String 非复制） | 3–5 周 | 依赖 ownership 排期，可与 P5/P6 并行 | `Vec[String]`/`Option[String]` 自动释放 |
| **P8** | M4 后段 `Index`/`IndexMut`（MIR place） | 3–5 周 | 依赖 P6 + MIR 能力 | `vec[i]` 读写、`map[k]` |
| **P9** | M6 后段：String 非复制 + 去 `free`（与 `ownership.md` P2 合并） | 随 ownership | — | 用户代码不再手 free |

排期建议（给 lead）：P1+P2 是"2 个机制并行、4–6 周"的第一批；P3+P4 是第二批（trait 抽象 + 闭包，6–8 周）；之后 P5/P6/P7 可三线并行（迭代、操作符、析构）；P8/P9 收尾。**stdlib 重塑分阶段跟随（见 `stdlib-api-guidelines.md` §3），每阶段只做被对应机制解锁的部分。**

---

## 九、暂缓清单（机制未落地前不要加进 std）

1. **泛型 print/`Display` 层**（`out.println[T]`、`to_display`）：M2a 前只能靠分类型 `print_*`，加了也是错形态。
2. **Option/Result/array 的方法层**：M1 未完成时方法可见性不稳定（数组无方法、泛型依赖方法镜像不完整），现在加只是把自由函数包一层。
3. **`String` 操作符/索引糖**（`+=`、`s[i] = b`）：M4 + String 所有权未定，方向可能返工。
4. **`Map`/`Set` 泛型容器**：依赖单态化 + M1 + M2b + M6 的组合，先例是 `MapIntInt`；现在加 `Map[K,V]` 会重复踩桥接坑。
5. **`io.open_read`/`open_write`/`_with` 系列别名**：M3 落地后全部由默认参替代，现在加纯属债务。
6. **`free`/`release` 新别名或 `defer close` 封装**：M6 的目标是删除它们，不是增加入口。
7. **`MutexGuard` 类 RAII 包装**：需要 M6 + 借用/生命周期语义（当前 `&self` 无 guard），先不要用结构体模拟。
8. **跨包闭包 API**（把 `\|x\| ..` 作为参数类型出现在 `.qi` 签名）：M5 未完成，接口格式会返工。

---

## 十、证据附录

### 10.1 探针矩阵（`target/debug/ql.exe run`，退出码=程序返回值；目录 `target/apidoc/probe/`、`target/apidoc/user_view/`）

| 探针 | 代码要点 | 结果 | 结论 |
| --- | --- | --- | --- |
| `appA` | `use std.string.String`; `text.len()` | exit 5 | 类型导入带 extend 方法（M1 已落地部分） |
| `appB` | `use std.string.String.len` 单方法 | exit 5 | 单方法导入可用 |
| `appAlias` | `use std.string as string`; `string.String.len(text)` | codegen error（`emitter/mod.rs:4532`） | 包别名/限定方法值不可用 |
| `appE` | `use std.array.len`; `[1,2,3].len()` | `unknown member 'len' on type '[Int; 3]'` | 数组无方法 |
| `pUserType` | `use dep2.Counter`; `.bumped(2)` | exit 42 | 跨包 struct 方法可自动发现 |
| `pNamed` | `shift(delta: 2, value: 40)` / `.bumped(by: 2)` | 42 | 命名参已落地 |
| `pDefault` | `fn open_port(port: Int = 8080)` | `expected ')' after parameter list` | 默认参缺失 |
| `structDefault` | `struct Config { port: Int = 8080 }` 省略字段 | ICE `renderer/mod.rs:5954` | 字段默认值链路未打通 |
| `traitBodylessConcrete` | bodyless trait + impl + 具体调用 | exit 7 | trait 具体静态分发可用 |
| `traitDefaultOverride` | 默认方法体 + 空 impl | exit 1 | 同包默认方法可用 |
| `traitDefault` / `traitSameFile` | `show[T: Named]` 泛型调用 | `only supports receiver methods with a concrete impl/extend target type`（`emitter/mod.rs:1452`） | 泛型约束分发缺失 |
| `dep5` | 依赖包 `pub trait` 带默认方法体 | 构建依赖时报同一错误 | 依赖包 trait 默认方法不可用 |
| `appCrossTrait` | 依赖包 bodyless trait + 本地类型 impl + 直接调用 | exit 5 | 跨包无默认方法 trait 可用 |
| `traitBuiltin` | `impl Doubled for Int` | `unknown member 'doubled' on type 'Int'` | 内置类型不能 impl trait |
| `pOps` | struct `==` / struct `<` | `==` 1；`<` 报错 | 结构相等内建、大小比较无协议 |
| `tOpAdd` | `"a" + "b"` | 报错 + 提示 `concat` | 无操作符协议 |
| `tIndexWrite` | `s[0] = 104` | `assignment through indexing is not supported yet` | 无索引赋值 |
| `pCustomIndex` | `p[0]` / `Vec[Int][0]` | `only arrays and tuples are indexable` | 无索引协议 |
| `tForCustom` | `for item in Boxed/Vec` | `cannot iterate over a value of type ..` | 无 Iterator |
| `cLocalCall` | 捕获局部+同函数调用 | 42 | 窄子集可用 |
| `pClosureCapture` | 捕获闭包作为实参 | `narrow non-'move' capturing-closure subset`（`closures.rs:342`） | 逃逸捕获不可用 |
| `cMove` | `move` 闭包 | 同上（`closures.rs:86`） | move 闭包不可用 |
| `cDirect` | `((x) => x + n)(37)` | **exit -1073741819（0xC0000005）** | 立即调用捕获闭包崩溃（bug） |
| `genericDrop` | `impl[T] Drop for Holder[T]` | `generic 'Drop' implementations are not supported yet`（`drop_impl.rs:370`） | 泛型 Drop 缺失 |
| `vecAnnot` / `vecCaps` | `var v: Vec[Int] = Vec.new(8)`; push/len/capacity | exit 2/8 | 标注后泛型方法可用 |
| `vecNoAnnot`（早前 `appD`） | `Vec.new(8)` 无标注 | `could not pick an instantiation for this direct call`（`emitter/mod.rs:3730`） | 泛型实例推断缺失 |

### 10.2 复核方法

- 行号：`Select-String`/`grep` 于当前 worktree 源码（`crates/**`、`stdlib/**`），每个引用行号在写作时复核。
- 行为：`F:\qlang\target\debug\ql.exe run <app>`（`ql check` 对带依赖的 bin 包会报 `referenced package ... missing interface artifact`，故统一用 `run`）；依赖用干净 stdlib 副本（只复制 `src/`、`qlang.toml`、`*.qi`，**不要复制 `target/`**，否则会触发包循环误报）。
- 已知局限：`target/debug/ql.exe` 构建于 2026-12-07 00:49，main 为 `cda4cc54`；探针结论以该二进制为准，机制落地后应重跑本矩阵。

### 10.3 与既有文档的关系

- 已覆盖：`docs/design/type-system.md`（trait 静态分发现状）、`docs/design/destructors.md`（Drop 验收清单）、`docs/design/monomorphization.md`（消费方单态化）、`docs/design/ownership.md`（String 所有权 P2）、`docs/design/stdlib-error-contract.md`（错误码）、`docs/design/influences.md`（默认参/闭包/trait 借鉴）。
- 本文增量：把"API 难用"逐条映射到机制、给出编译器触点/工作量/风险/回归矩阵，并明确 M1 其实已部分落地（避免排期重复投入）。
- 不修改 `docs/plans/index.md`（另一任务在改）。
