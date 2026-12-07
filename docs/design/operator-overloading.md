# 运算符重载与索引协议（M4）设计 RFC

| 项 | 值 |
| --- | --- |
| 任务 | task-172（M4 设计：运算符重载 / 索引协议） |
| 基线 | `main` = `35c493ea` |
| 分支 | `m4-operator-rfc`（仅本文档一个提交） |
| 作者 | m4design（设计 agent） |
| 状态 | 草案，待 lead 决策（见 §11） |
| 性质 | 本 RFC 只做设计，**不落地产品代码**；所有判断以基线实测为准，探针与复现命令见附录 A |
| 相关 | `docs/design/ergonomics-mechanisms.md` §四、`docs/design/trait-mechanism.md`、`docs/design/destructors.md`（M6）、`docs/design/stdlib-api.md`、`docs/design/stdlib-api-guidelines.md` |

---

## 0. 结论摘要（TL;DR）

1. **现状比任务描述乐观**：`String == String`、`struct`/`enum` 的 `==`/`!=`、`String` 的 `<` 在基线**都已经能用**（内容/结构比较，探针 p04/p05/p06/p07）。M4 不需要"补齐相等"，需要的是**运算符重载的机制**：`+`（`String` 与用户类型）和用户类型的大小比较。
2. **三条路径中推荐 A（编译器内建特化白名单）**，理由是 B 在现有 trait 机制下**表达不了**"实现者自身"（`Self`/关联类型在 `trait-mechanism.md` §9 不做清单里），C 依赖 `concat` 方法可见性而单文件模式根本不可见（p13），且把 `==` 改成方法派发会破坏已落地的结构相等。
3. **推荐分期**：
   - **M4.1（最小可行集，零跨里程碑硬依赖，约 1.5–2 周 / 450–650 LOC）**：`String + String` 走编译器内建 lowering（typeck 放行 → MIR 显式 rvalue → codegen 发射 `malloc`+`memcpy`），语义对齐 stdlib `concat`；`+=` **不在 M4.1**。
   - **M4.1b（可选，与 M6 P2 同窗，约 3–5 天 / 150–250 LOC）**：`+=` 语法糖；P2 之前做会泄漏旧串，故不作为独立发布项。
   - **M4.2（约 3–5 周 / 1300–1800 LOC）**：用户类型 `Add`/`PartialEq`/`Ord` 的**编译器内建协议白名单**（协议签名按 impl 目标类型代入校验，lowering 到**具体 trait 方法调用**，复用基线已能工作的路径）+ `Index` 只读（返回值）。`IndexMut`/索引赋值、`&` 引用返回不在 M4。
4. **`String` 永远保持"编译器内建类型的内建运算符"**，不进协议白名单，避免两条实现（stdlib `concat` 与内建 lowering）语义漂移。
5. 与 `docs/design/` 现有文档有 3 处口径冲突（§2.3、附录 C），本 RFC 一律以实测为准，并列出需要 M4 实施时同步修订的文档清单（§10.3）。

---

## 1. 目标与范围

M4 的目标（沿用 `ergonomics-mechanisms.md` §4.1–4.7，按实测修订）：

- 让用户类型能参与语言内建运算符：`+ - * / %`、`== !=`、`< <= > >=`；
- 让 `String` 能用 `+` 拼接；
- 让容器类用户类型能读索引 `v[i]`（本 RFC 明确：**首期只做只读、返回值**）；
- 保持数值运算符的既有语义与代码生成不变（不得为了统一而重写数值路径）。

不在 M4 目标内、但必须在此写清边界的内容见 §8。

---

## 2. 实测事实

### 2.1 探针矩阵（基线 `35c493ea`，`cargo build -p ql-cli` 后实测）

单文件模式 = `ql check <file>` / `ql run <file>`；项目模式 = `ql project init` + `use std.string.String.concat` 后 `ql run <dir>`。

| # | 探针 | 命令 | 结果 | 关键输出（原文） |
| --- | --- | --- | --- | --- |
| p01 | `"a" + "b"` | check | ❌ | `p01_str_plus.ql:2:18: binary operator `+` expects numeric operands, found `String` and `String`` + note 指向 `a.concat(b)`/`use std.string.String.concat` |
| p02 | `text += "b"` | check | ❌ | `p02_str_plus_eq.ql:3:11: expected expression`（`+=` 无 token） |
| p03 | `Int` 算术/比较 | run | ✅ 42 | — |
| p04 | `"a" == "a"` / `!=` | run | ✅ 42 | String 相等按内容，无 import |
| p05 | `struct` 的 `==`/`!=` | run | ✅ 42 | 结构相等已内建 |
| p06 | `enum`（含 payload）`==`/`!=` | run | ✅ 42 | 判别式+负载比较 |
| p07 | `"abc" < "abd"` | run | ✅ 42 | String 比较可用 |
| p08 | `unsafe { &value }` 得 `*const Int`，指针 `==` | run | ✅ 42 | 按地址比较 |
| p09 | `Pair < Pair` | check | ❌ | `p09_struct_lt.ql:8:8: comparison operator `<` expects compatible numeric or string operands, found `Pair` and `Pair`` |
| p10 | `trait PairAdd { fn add(self, other: Pair) -> Pair }` + impl，`a.add(b)` 具体类型直调 | run | ✅ 10 | 具体类型 trait 方法直调**基线已可用** |
| p11 | 同 p10 但写 `a + b` | check | ❌ | `p11_user_add_operator.ql:19:13: binary operator `+` expects numeric operands, found `Pair` and `Pair``（不查 trait，无 note） |
| p12 | `[T: PairAdd]` 泛型函数内 `left.add(right)` | run | ✅ 10 | 内联 bound 直调可用 |
| p13 | **无 stdlib 依赖**单文件 `text.concat("b")` | check | ❌ | `p13_str_concat_method.ql:3:18: unknown member `concat` on type `String`` |
| p14 | 同一 trait 两个 impl（`Pair`/`Triple`）各实例化 | run | ✅ 42 | 按实例派发；IR 符号含 `__ql_bridge_local_combine__generic_Pair` |
| p15 | M2 fixture `trait_bound_static_dispatch.ql`（含 `where` 子句） | run | ❌ | `function `name` has no body to lower` + `LLVM IR backend foundation only supports receiver methods with a concrete impl/extend target type` |
| p16 | M2 fixture `trait_bound_default_dispatch.ql`（默认方法经 bound） | run | ❌ | 同 p15 两类错误 |
| p17 | `[T: Named]` 单 impl | run | ✅ 6（单文件与项目模式一致） | — |
| p18 | `where T: Named` 子句 | run | ❌ | 同 p15；单文件与项目模式**都失败** |
| p19 | `[T: Named + Counter]` 多 bound | run | ✅ 6 两种模式 | — |
| p20 | 泛型函数转发 bound 调用 | run | ✅ 11 两种模式 | — |
| p21 | Named 两 impl 两实例化 | run | ✅ 14 两种模式 | — |
| p22 | 多 impl + 多 bound + 转发、无 where | run | ✅ 27 | — |
| p13b | 项目模式 `text.concat("b") == "ab"` | run | ✅ 42 | M1（`720aadbe`）跨包 extend 方法可见已合入 |
| p01b | 项目模式 `"a" + "b"` | run | ❌ 1 | 仍是 p01 的错误+note |

### 2.2 与 task-172 描述的冲突（以实测为准）

| 任务描述 | 实测 | 裁定 |
| --- | --- | --- |
| "结构体 `==`/`!=` 报错，需要补齐" | p05 通过（BTreeMap/BTreeSet 等已依赖它） | 已可用，M4 **不实现**，只做语义审计（§5.1.3） |
| "枚举相等报错，需要补齐" | p06 通过 | 同上 |
| "`a < b` 报 numeric operands" | p09 属实，但错误文本是 `comparison operator` 不是 `binary operator` | 属实；错误路径与 `==` 已分裂（`typing.rs:6101` vs `:6213`/`:6160`），M4.2 需统一 |
| "String `+` 与 `+=` 报错" | p01/p02 属实 | 属实，M4.1/M4.1b 的目标 |
| "边界：泛型 `T + T` 报错" | 属实（`builtin-methods.md:430` 已记录） | M4.2 不解决泛型算术；仍报错（非目标，见 §8） |

> 建议 lead 更新 task 口径，避免后续按旧描述验收 M4。

### 2.3 与现有设计文档的冲突

1. `docs/design/stdlib-api.md:651`：把 `left.concat(right)` 标为 TARGET 并写"`+` 不支持 String"——这是**当前事实**，M4.1 后需改为"`+` 支持 String，`concat` 保留"。`docs/design/stdlib-api-guidelines.md` 阶段 5 已把 `String + String` 列为 M4 目标，与本 RFC 一致。
2. `docs/design/ergonomics-mechanisms.md` §4.2 建议 `a + b → Add.add(a, b)`、`String + String → String.concat`、`==/!= → PartialEq.eq/ne`。**实测冲突**：p13 证明单文件模式下 `String` 方法不可见，`String + String` 无法映射到 `concat`；`==` 已内建结构比较，改成方法派发会破坏 p05/p06 且要求所有 struct 定义 `PartialEq`（规模化破坏）。本 RFC 改为"`String + String` 编译器内建 lowering；`==` 保持内建优先、协议只在显式 opt-in 时接管"。
3. `docs/design/builtin-methods.md:234` 写"不做运算符重载"——那是该文档的范围声明，M4 实施后需补一句"见 `operator-overloading.md`"。
4. `docs/design/standard-library.md:400` 已记录 2026-12-04 结构相等可用，:387/:390 记录泛型 `T` 的 `<`/`+` 报错，与实测一致，作为交叉佐证。

### 2.4 实施状态（M4.1 已落地，2026-12-07 实测）

`String + String` 按 §5.2 的路径 A 落地，`ql run` 实测单文件与项目两种模式都 exit 42：

| 触点 | 落地位置 | 实测口径 |
| --- | --- | --- |
| typeck | `crates/ql-typeck/src/typing.rs` 的 `check_binary` `Add` 分支 | 两侧都是 `String` 时在数值判定之前返回 `Ty::String`；原 `:6113-6116` 的 concat 专用 note 删除 |
| MIR | `crates/ql-mir/src/operand.rs` 的 `Rvalue::StringConcat { left, right }`，`crates/ql-mir/src/lower.rs` 的 Binary 分支按 typeck 静态判定分流 | 渲染为 `a ++ b`（`render.rs`），MIR 单测直接断言该变体存在、数值 `+` 不被误降 |
| codegen | `crates/ql-codegen-llvm/src/renderer/mod.rs` 的 `render_string_concat`；`emitter/mod.rs` 按需注入声明 | 拆 `{ptr, len}` → `malloc(len_l + len_r)`（总长为 0 时 `malloc(1)`）→ 两次 `memcpy` → 组装聚合值；分配失败退化成 `{null, 0}`（与 stdlib `concat_text` 逐条对齐）。`malloc`/`memcpy` 声明用 `declare ptr @…(` 探测去重，既有 extern 声明的金样不重复注入 |
| borrowck | `crates/ql-borrowck/src/analyze.rs` 的 `StringConcat` arm | 两个操作数按 consume（移动）登记，为 M6 P2 的非 Copy `String` 铺路；P2 前 `String` 是 Copy，该登记不产生新诊断 |
| 诊断 | 同上 typeck 分支 | `String + String` 无诊断；`String + Int`/`Int + String` 保留原文本 ``binary operator `+` expects numeric operands, found `String` and `Int```，且**不再带** concat note（note 随放行删除）；数值 `+` 文本与行为不变 |

测试入口：typeck `crates/ql-typeck/tests/string_concatenation.rs`（4 条：双 `String` 放行含链式/字面量、`String + Int` 原文本、`Int + Int` 不回归、泛型 `T + String` 不误放行）；MIR `crates/ql-mir/tests/lowering.rs`（显式 `++` 与数值反例 2 条）；IR 金样 `fixtures/codegen/pass/string_concat.ql` → `tests/codegen/pass/string_concat.ll`（`crates/ql-cli/tests/codegen_core_ir.rs` 的 `string_concat_llvm_ir`）；可执行例 `ramdon_tests/executable_examples/130_sync_string_concat.ql`、`131_sync_string_concat_unicode.ql`（均 exit 42，手工 `free` 结果块并校验两操作数在拼接后仍可读）；项目模式 `crates/ql-cli/tests/project_run_string_concat.rs`（2 条，真实 stdlib：结果交给 `std.io.free_string` 返回 0、字面量返回 1）。

与 §5.2 实施步骤的差异：`Rvalue::StringConcat` 的 lowering 点落在 `ql-mir/src/lower.rs` 的 Binary 分支（按 typeck 判定提前分流），而不是在通用 Binary 构造之后改写；其余步骤（typeck、codegen、声明注入、borrowck 登记）与计划一致。

仍未实现（按 §6/§8 不变）：`+=`（M4.1b，等 M6 P2 的非 Copy/析构）、`Index` 只读（M4.2 后半，尚未开工）、`==`/`!=` 继续内建优先。用户类型运算符协议已由 M4.2a/M4.2b 两片落地（§2.5/§2.6）。

### 2.5 实施状态（M4.2a 已落地，2026-12-07 实测）

M4.2a 给五个算术操作符接上用户类型的**前缀协议**：同包 `impl`/`extend` 块里声明 `op_add` / `op_sub` / `op_mul` / `op_div` / `op_rem`，左右操作数是同一个具名类型时，`a + b` 等价于 `a.op_add(b)`（其余四个同理）。跨包（`.qi` imported 通道）、比较操作符、`==`/`!=`、`+=` 都不在本切片。

| 触点 | 落地位置 | 实测口径 |
| --- | --- | --- |
| typeck 协议表 | `crates/ql-typeck/src/operator_protocol.rs`（新增 187 行；模块声明在 `crates/ql-typeck/src/lib.rs:14`） | `protocol_for` 只认 `Add/Sub/Mul/Div/Rem` → `+ - * / %` → `op_add … op_rem`，`==`/`!=` 不在表内。`check_signature` 依次拒绝：没有接收者、接收者之外的参数不是恰好 1 个、右操作数参数带默认值、右操作数参数类型与右操作数不兼容。`same_nominal_operand_ty` 要求两侧都是同一个 `Ty::Item` 且泛型实参双向兼容 —— 泛型参数、`Ty::Import`、字面量都不命中，避免把 `T + T` 或跨包类型卷进来。 |
| typeck 钩子 | `crates/ql-typeck/src/typing.rs:4377` `check_operator_protocol`，调用点 `:6402`（`check_binary` 算术分支、数值/指针/内建 `String` 判定之后、`expects numeric operands` 之前） | 命中后把 `MemberTarget::Method` 记到 `expr_id` 上（MIR 的唯一依据），并复用成员查找 `select_member_target`（当前 `typing.rs:4992`，impl > extend > trait 默认 > 字段）。泛型接收者的返回类型从接收者钉死（`method_impl_bindings` + `call_generic_bindings` 只吃右操作数），`Pair[Int] + Pair[Int]` 得到 `Pair[Int]` 而不是留着 `T`。返回类型不限（`+` 返回 `Int` 也合法）。 |
| MIR | `crates/ql-mir/src/lower.rs:2394` Binary 臂；新增 `lower_operator_call`（`:3075`）；`lower_call_arguments`（`:3162`）由 `lower_call_components`（`:3108`）抽出 | Binary 上有方法目标 → 直接生成 `Rvalue::Call { callee: Constant::Function { method_function_ref(...) }, args: [receiver, right] }`。接收者按方法接收者模式 lower（`&self` 按 place、`self`/`var self` 按值并写回），右操作数按形参 by-value。**codegen 零改动**：IR 里就是一次普通 `call`。 |
| 诊断 | 同上 typeck 分支 | 命中：无诊断。具名同型但没有协议方法：``binary operator `+` is not defined for `Pair``` + note 给出可复制的 ``fn op_add(self, other: Pair) -> Pair``（原来那条 `expects numeric operands, found `Pair` and `Pair`` 只留给非具名同型）。签名不合法：`operator protocol method `op_add` …` 四条文案。歧义：沿用成员访问的 ``ambiguous method `op_add` on type `Pair`; multiple matching methods found``。 |

测试入口（2026-12-07 实测）：typeck 14 条 `crates/ql-typeck/tests/operator_protocol.rs`（五个符号全表；缺失方法文案；返回类型由方法决定；`self`/`&self`/`var self` 三种接收者；泛型接收者实例化与实参必须同型；无接收者/参数个数/默认值/右操作数类型四条签名诊断；两个候选报歧义；普通方法名 `add` 不参与；同包 `fn op_add` 不带 `pub` 也可用；内建数值与 `String + String` 不回归）。IR 金样 `fixtures/codegen/pass/operator_protocol.ql`、`operator_protocol_generic.ql` → `tests/codegen/pass/operator_protocol.ll`、`operator_protocol_generic.ll`（`crates/ql-cli/tests/codegen_core_ir.rs:455`、`:461` 的 `operator_protocol_llvm_ir` / `operator_protocol_generic_llvm_ir`；generic 金样里可见 `@…op_add__inst_Int` 实例化）。可执行例 `ramdon_tests/executable_examples/133_sync_operators_struct.ql`、`134_sync_operators_generic.ql`（均 exit 42；覆盖字段写回与 `Int/Bool/String` 三个实例化）。项目模式 `crates/ql-cli/tests/project_run_operator_protocol.rs:124` 的 `project_check_then_run_resolves_the_operator_protocol_across_files`（同包两个文件，`ql check` 通过 + `ql run` exit 42）。

实现期确认的边界：

- **内建永远优先**：数值算术、指针、`String + String` 在查协议表之前就返回；全量 typeck 测试与既有金样逐字节不变。
- **同包可见性等同普通方法**：`fn op_add` 不带 `pub` 在同包另一个文件里也能驱动 `+`（实测 `ql check` 两文件 ok）；`pub` 过滤是跨包 `.qi` 通道的事，留给 M4.2b。
- **返回类型由方法决定**：`a + b + c` 要求 `a + b` 的结果类型自己也有 `op_add`，与手写 `a.op_add(b).op_add(c)` 相同。
- 顺带观察（未纳入本切片验收）：项目模式下依赖包的 `pub struct` 与方法经 bridge 复制成本地 `Ty::Item`，消费方 `a + b` 在 `ql run`（探测 exit 63）与 `ql check --sync-interfaces` 都能跑通；纯 `.qi` imported 通道未验证，M4.2b 负责两条通道一致，因此**不宣称跨包操作符已支持**。M4.2b 已把这条观察转正（`.qi` 与 bridge 两条通道同时验收），见 §2.6。

### 2.6 实施状态（M4.2b 已落地，2026-12-07 实测）

M4.2b 补齐 M4.2a 留下的三件事：比较操作符、跨包两条通道（`.qi` imported 与 bridge）、诊断与保留名校验。

| 触点 | 落地位置 | 实测口径 |
| --- | --- | --- |
| 比较协议 | `crates/ql-typeck/src/operator_protocol.rs` 的 `ProtocolCategory::{Arithmetic, Comparison}` | `op_lt`/`op_le`/`op_gt`/`op_ge` 分别接 `<`/`<=`/`>`/`>=`；返回类型必须是 `Bool`，否则报 ``operator protocol method `op_lt` must return `Bool` for `<`, found `Int``` + note ``comparison operators produce a boolean; change the return type of `op_lt` to `Bool``；算术五个符号返回类型仍不限。签名校验与 M4.2a 相同（无接收者、右操作数参数不是恰好一个、参数带默认值、参数类型与右操作数不兼容）。 |
| 保留名与 `op_` 校验 | 同上 `RESERVED_METHODS = ["op_eq", "op_ne"]`、`PROTOCOL_METHODS: [&str; 9]` | 声明 `op_eq`/`op_ne` 在声明处报 ``operator protocol method `op_eq` is reserved but not implemented``，note 说明 `==`/`!=` 仍走内建结构相等；`op_` 前缀但不在九个协议名内的（如 `op_foo`）报 `` `op_foo` is not an operator protocol method ``，note 列出九个合法名。 |
| 跨包 `.qi` 通道 | `crates/ql-typeck/src/typing.rs:4512` `check_imported_operator_protocol`、`:4631` `check_imported_operator_method`、`:4677` `imported_operand_compatible` | `ql check` 经 `.qi` 的 `ImportedMethodTable`（`Ty::Import`）解析：只有 `pub` 方法可见，私有方法报 ``method `op_add` on type `dep.Point` is private to package `dep```，多个候选报 ``ambiguous method `op_add` on type `dep.Point`; multiple matching methods found`` 并逐条列出 package / source_path:line；`.qi` 里右操作数类型常写成短名 `Point`，`imported_operand_compatible` 补 `dep.` 全限定后比较。imported 命中不写 `MemberTarget`（MIR 走 bridge 的函数引用，不走普通方法调用）。 |
| 跨包 bridge 通道 | 未改 `crates/ql-cli/src/dependency_bridge*` 与 `crates/ql-mir` | `ql run` 里依赖包方法经 bridge 复制成本地 `Ty::Item`，仍走同包协议解析（`check_same_package_operator_protocol`）；两条通道用同一个 fixture 同时验收，不需要改 bridge。 |
| 诊断 | `typing.rs` 三个新 helper（ambiguous / private / imported-origin note） | 全部带 span、无 panic；unknown / ambiguity / private / wrong-return 四类文案与 M4.2a 同包版一致，跨包版附加 `it is declared at ...` 或 `is declared in package ... at ...` note。 |

测试入口（2026-12-07 实测）：typeck `crates/ql-typeck/tests/operator_protocol.rs` 共 26 条（M4.2a 14 + M4.2b 12：比较四符号表、比较返回类型、保留 `op_eq`、非法 `op_foo`、imported 算术/比较正例、全限定类型实参、imported 比较返回类型、imported 私有、imported 歧义、imported 缺方法、imported 右操作数类型不符、内建比较不回归）。可执行例 `ramdon_tests/executable_examples/146_sync_comparison_operators_struct.ql`（四个比较符号 + `&self` 之后仍可读，exit 42）、`147_sync_comparison_operators_chain.ql`（`Point + Point < Point` 链式与 while 里 `current + Point { .. }`，exit 42）。项目模式 `crates/ql-cli/tests/project_run_operator_protocol.rs` 2 条：M4.2a 的同包跨文件一条 + 新增 `project_check_then_run_resolves_imported_operator_methods`（依赖包 `dep` 定义 `op_add`/`op_lt`，消费者只 `use dep.Point`；先 `ql project emit-interface` 再 `ql check` 0 errors、`ql run` exit 42，钉住 `.qi` 与 bridge 两条通道一致）。IR 金样不变：MIR 仍把协议调用降成普通 `Rvalue::Call`，无新增/修改金样。

实现期确认的边界：

- **`==`/`!=` 仍内建**：`op_eq`/`op_ne` 在声明处就报 reserved，`a == b` 不查协议表。
- **比较结果必须是 `Bool`**：`op_lt` 返回 `Int` 时 `a < b` 直接报错，不做隐式转换。
- **跨包可见性**：只有 `pub` 的 `op_*` 能从依赖包驱动操作符；同包不受 `pub` 限制（与 M4.2a 一致）。
- **两条通道语义一致**：同一 fixture 在 `ql check`（`.qi`）与 `ql run`（bridge）都必须 exit 42，任一通道解析不到都会在 CI 立刻暴露。

---

## 3. 机制盘点（基线实测）

### 3.1 typeck

| 位置 | 现状 | M4 相关动作 |
| --- | --- | --- |
| `crates/ql-typeck/src/typing.rs:6101` | 二元算术只接受数值；`&&` 是短路特例 | M4.1 放行 `String + String`；M4.2 加协议查表 |
| `crates/ql-typeck/src/typing.rs:6113-6116` | `String + String` 专用 note（"call the `concat` method"） | M4.1 删除/改写该 note |
| `crates/ql-typeck/src/typing.rs:6160-6194` | `==`/`!=` 走 `equality_compatible`（`:292`，再要 `structurally_comparable`），:6176/:6183 报错 | 不改为方法派发；M4.2 增加"显式协议优先"的决策点 |
| `crates/ql-typeck/src/typing.rs:6213` | `< <= > >=` 只接受"数值或 String 兼容" | M4.2 加协议；错误文案区分"结构体没有大小比较，可 impl Ord" |
| `crates/ql-typeck/src/typing.rs:2887` | 索引只接受数组/元组 | M4.2 加 `Index` 只读 |
| `crates/ql-typeck/src/typing.rs:6372` | 索引赋值不支持 | **M4 不做**（§8） |
| `crates/ql-typeck/src/types.rs:1163` | `pub fn structurally_comparable(...)`，深度上限 64；`Ty::Unknown`/`Generic` 放行 | `==` 语义的唯一真源，M4 引用不重写 |
| `crates/ql-ast/src/expr.rs:128-149` | `BinaryOp` 枚举含 `Add…LtEq`、`Assign` | M4.1b 需新增复合赋值节点或 parser 内联解糖 |
| `crates/ql-lexer/src/lexer.rs:163` | 只有 `'+' => TokenKind::Plus`，无 `+=` | M4.1b |
| `crates/ql-fmt/src/exprs.rs:149-166` | 运算符重打印映射（`BinaryOp::Assign => "="` 等） | M4.1b 若保留 `+=` 需同步 |

关键结论：**`==`/`!=` 与 `<` 走两条不同路径**，且 `==` 已内含"结构可比较"概念；M4.2 引入协议时必须明确"内建结构相等优先、协议需显式 opt-in"（§5.3）。

### 3.2 MIR 与 codegen

| 位置 | 现状 | M4 相关动作 |
| --- | --- | --- |
| `crates/ql-mir/src/operand.rs:32-35` | `Operand` 只有 `Place`/`Constant`，**不带类型** | 决定 M4.1 必须新增显式 rvalue 变体（codegen 无法可靠反推 String 类型） |
| `crates/ql-mir/src/operand.rs:65` | `Rvalue::{Use, Tuple, Array, …, Binary{left,op,right}, Unary{..}, Call{..}, …}` | M4.1 新增 `Rvalue::StringConcat { left, right }`（或等价 `BuiltinOp`） |
| `crates/ql-mir/src/lower.rs:331/412` | `Binary` lowering，数值在 :344-356/:424-451 折叠；:2315 构造 `Rvalue::Binary` | M4.1 在 typeck 判定为 `String` 时改走新变体 |
| `crates/ql-codegen-llvm/src/emitter/mod.rs:4863` | `Rvalue::Binary` 分发（含短路 panic、:4880-4895 聚合比较） | M4.1 加 `StringConcat` 分支 |
| `crates/ql-codegen-llvm/src/emitter/mod.rs:5244-5248` | 运行时函数声明注入模式（`memcmp`） | 复用同一模式注入 `malloc`/`memcpy` |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:7084` | String 相等按内容（`memcmp`），证明 codegen 已内建 String 布局 `{ptr, len}` | M4.1 直接复用该布局 |
| `crates/ql-borrowck/src/analyze.rs:1587-1606`、`:1346` | 移动目标/移动原因（`MoveDroppableValue` 已存在） | M4.1 需把新 rvalue 的两个操作数标记为"移动"（为 M6 P2 非 Copy 提前对齐） |

### 3.3 trait 机制边界（`docs/design/trait-mechanism.md`）

- §9（:27、:96、:113）明确不做：`Self` 类型、关联类型、supertrait、方法级泛型、`dyn`/vtable。
- 因此**写不出** `trait Add { fn add(self, other: Self) -> Self }`——trait 方法签名只能写具体类型，无法表达"实现者自身"。这是路径 B 的硬伤（§4.2）。
- 基线"泛型 bound 直调"能工作（p12/p14/p17/p19/p20/p21/p22），但机制是 **ql-cli 的 generic bridge 源码重写**（IR 符号 `__ql_bridge_local_<fn>__generic_<T>`；`crates/ql-cli/src/build_source_rewrites.rs:68`、`crates/ql-cli/src/dependency_generic_bridge/rendering.rs:147`），不是 codegen trait 派发；`where` 子句与默认方法经 bound 在基线失败（p15/p16/p18），M2 分支 `d73a880f`（未合入 main）在 codegen 单态化层补齐（新增 `crates/ql-codegen-llvm/src/trait_dispatch.rs` 等）。
- **具体类型 trait 方法直调基线可用（p10）**——这是 M4.2 选"lowering 到具体 trait 方法调用"的关键依据：不需要 codegen 新增派发逻辑。

### 3.4 包可见性与 M1

- 无 stdlib 依赖时 `String` 的方法不可见（p13）；有依赖 + `use std.string.String.concat` 时可用（p13b，M1 `720aadbe` 已合入）。
- 因此 **`+` 必须像 `==` 一样"无 import 可用"**：不能依赖方法可见性/包依赖，直接决定了"语法降级为方法调用"（路径 C）不能作为默认实现。

### 3.5 `String` 所有权与 M6

- 基线 `String` 是 Copy、无 `Drop`（`impl Drop for String` 被禁），靠手动 `free_string`；`concat_text` 在 `stdlib/packages/string/src/lib.ql:437` 起用 `extern "c"` 的 `malloc`/`memcpy`（`:51-54`）实现，`concat` 接口声明 `stdlib/packages/string/std.string.qi:76`。
- M6 P2 后 `String` 非 Copy + `Drop`：`a + b` 将**移动**两个操作数；`a = a + b` 依赖已修好的重赋值析构旧值（`f6ad76b6`，G7）。
- 推论：**M4.1 现在就应把 `StringConcat` 定义为消耗操作数的 rvalue**，否则 P2 落地时 `+` 直接停止编译；`+=` 在 P2 前做会泄漏旧块，故推迟（§6.2）。

---

## 4. 三条候选实现路径

### 4.1 路径 A：编译器内建特化白名单

做法：编译器已知"哪些类型/协议用哪些运算符"，不走通用 trait 机制。

- **M4.1（`String`）**：typeck 在 `typing.rs:6101` 对 `String + String` 放行并返回 `String`；MIR 生成显式 `Rvalue::StringConcat`；codegen 发射 `malloc(len_l+len_r)`（空结果仍分配，对齐 `concat_text`）+ 两次 `memcpy` + 构造 `{ptr, len}`。语义唯一真源 = stdlib `concat_text`（实做时以该函数为规范，逐条对齐：空串、零长度、分配失败返回空串等）。
- **M4.2（用户类型）**：编译器内建**协议白名单**（`Add`/`Sub`/`Mul`/`Div`/`Rem`/`PartialEq`/`Ord`，名字与形状固定），impl 签名按 impl 目标类型**代入校验**（`extend Pair { fn add(self, other: Pair) -> Pair }` 合法；`other: Int` 不合法），operator ←→ 方法名映射固定；lowering 到**具体 trait 方法调用**（p10 已证明可行），codegen 零改动；协议 impl 进 `.qi` 供跨包使用。
- 优点：无跨里程碑硬依赖；单文件/项目模式行为一致；诊断可以精确（"`Pair` 没有实现 `Add`，写 `extend Pair { fn add(...) }`"）；数值路径完全不动（零数值回归）。
- 缺点：trait 机制里出现"编译器内建协议"第二套概念，长期与 M2+ 的 `Self` 收敛需要一次清理；跨包 `.qi` 记录是新增面（`crates/ql-project/src/render.rs`）。

### 4.2 路径 B：复用 M2 trait 静态派发

做法：定义 `trait Add { fn add(self, other: ???) -> ??? }`，`a + b` → 按 M2 静态派发调用 `Add::add`。

阻碍（实测/文档双向确认）：

1. **签名表达不了**：需要 `Self`/关联类型（`trait-mechanism.md` §9 不做），trait 方法只能写具体类型，无法表达"实现者自身"；
2. **`String + String` 更糟**：`String` 是内建类型，方法定义在 stdlib 包且无依赖时不可见（p13），`+` 必须无 import 可用；
3. **`==` 会破约**：已内建结构相等（p05/p06）要改成方法派发，则所有 struct 用户都得 impl `PartialEq`——规模化破坏，且与 `structurally_comparable` 双真源；
4. 依赖 M2 合入（当前 `where`/默认方法在基线与 M2 分支行为不同），M4.2 会与 `trait_dispatch.rs` 的派发逻辑并行演进。

结论：**不作为 M4 的实施路径**；作为长期收敛方向，需先由 M2+ 扩张 `Self`（§7）。

### 4.3 路径 C：语法降级为方法调用

做法：`a + b` 编译期改写成方法调用（`a.add(b)` 或 `Add::add(a,b)`），完全复用方法解析/可见性规则。

- 对用户类型可行（p10 证明），但生态上要求每个类型都有对应方法，且**可见性**成为运算符可用性的前置（无 import 就不可用）——与 `==` 现状（无 import 可用）不一致；
- 对 `String + String` **不可行**：p13 单文件模式 `concat` 不可见；若要可用就得强制所有项目默认依赖 `std.string`（非目标）；
- `a + b` 与 `a.add(b)` 的解析/诊断/自动补全会分叉，用户难以理解"为什么写了 impl 还是不认"。

结论：**不作为默认降级机制**。保留为"用户显式写法"（文档推荐：`a.add(b)` 作为 escape hatch），并由 M4.2 的协议机制覆盖运算符形态。

### 4.4 对比与决策

| 维度 | A 内建特化白名单 | B 复用 M2 trait 派发 | C 语法降级方法调用 |
| --- | --- | --- | --- |
| `String + String` | ✅ 内建 lowering | ❌ 签名/可见性双重阻碍 | ❌ 可见性阻碍 |
| 用户类型 `+`/`<` | ✅（M4.2 白名单） | ⚠️ 需 `Self`（M2+ 扩张） | ✅ 但依赖可见性/import |
| `==` 现状兼容 | ✅ 内建优先 | ❌ 破约（需全员 impl） | ❌ 破约 |
| 跨里程碑依赖 | 无（M4.1） | 硬依赖 M2 合入 + 扩张 | 无（但需 M1 可见性） |
| codegen 改动 | M4.1 小；M4.2 零 | 依赖 M2 派发 | 零 |
| 回归风险 | 低（数值路径不动） | 高（trait 语义全量） | 中（方法解析分叉） |
| 诊断质量 | 高（可精确提示） | 中（bound 报错冗长） | 低（"unknown member"） |
| 长期收敛 | 需一次并入 M2+ `Self` | 天然统一 | 不需要机制 |

**决策：A 为主线；B 是 M2+ 引入 `Self` 后的长期收敛目标；C 只作为用户显式写法存在。**

---

## 5. 推荐方案细则

### 5.1 语义规范

#### 5.1.1 `String + String`（M4.1）

- `left + right : String`，结果 = 新分配的 `{ptr, len}`，内容为 `left` 的字节后接 `right` 的字节；**返回值、按值消耗两个操作数**（P2 后为移动语义；P2 前 String 是 Copy，语义不变）。
- 与 stdlib `concat_text` 一致：空结果仍持有有效指针（不产生悬垂/空指针），分配失败返回空串（现有 runtime 约定），`concat` 的语义即 `+` 的语义。
- 不合法的组合保持原错误文本（`String + Int`、`String + &String`、`Int + String` 仍是 `binary operator '+' expects numeric operands, ...`；具体文本见 §10.2）。
- 编译器不为 `String` 注册协议 impl（即使用户写了 `extend String { fn add }` 也不接管 `+`）；`Set`/`Vec` 这类 stdlib 类型同理由各自 stdlib 决策。

#### 5.1.2 `+=`（M4.1b，可选）

- `a += b` 解糖为 `a = a + b`（纯语法层）；因此 `Int += Int`、`String += String`、用户类型（M4.2 后）自动成立。
- 目标位置限制：只接受局部变量与字段投影（沿用现有可赋值 place 能力）；`arr[0] += 1` 仍按"索引赋值不支持"报错，并加一句提示"先取出再写回"。
- **语义依赖 M6 P2**：P2 前 `a = a + b` 会把旧串泄漏（无 Drop），故与 P2 同窗发布；若 lead 要求提前，需在 RFC 附录显式记录"已知泄漏"（不推荐）。

#### 5.1.3 `==`/`!=`（审计，不实现）

保持现状：内建结构/内容相等优先。M4.1 只做三件事：把 p04/p05/p06 纳入回归矩阵；把 `structurally_comparable` 的语义写进文档（哪些类型可比较、深度上限 64、`Unknown` 放行）；M4.2 决定"显式 `impl` 何时能覆盖内建相等"——**推荐不支持覆盖**（内建优先，避免语义分叉；用户要自定义相等用方法 `eq_custom`）。

#### 5.1.4 用户类型 `<` 等（M4.2）

- 协议：`extend Pair { fn lt(self, other: Pair) -> Bool }` 等（或统一 `cmp` 返回枚举，二选一，见 §11 决策项）；`a < b` → `Pair::lt` 调用。
- 错误文本改为：`comparison operator '<' requires 'Pair' to provide `lt`; implement `extend Pair { fn lt(self, other: Pair) -> Bool }`，单类型操作数（不做 `Int < MyType` 混合）。

#### 5.1.5 `Index` 只读（M4.2）

- `v[i]`（用户类型）→ 具体 trait 方法调用 `index(self, index: Idx) -> Element`；**首期返回元素值（拷贝）**，不返回引用（语言没有 `&T` 返回，`ergonomics-mechanisms.md` §4.2 已承认该限制）。
- 元素非 Copy 时，返回值的所有权语义在文档中明确"由 container 的实现负责"；`Vec[T]` 这类真实容器首期**不承诺**元素引用语义，只保证 Copy 元素与文档警告（`ergonomics-mechanisms.md` §4.5 的风险条目）。
- 索引越界行为由实现方决定（panic/abort），编译器不统一；数组/元组的越界检查维持现状。
- `s[i]`（String 按字节）与 `s[i] = b` **不在 M4**：需先定"字节还是字符"，牵涉 M6 ownership 与 UTF-8 语义（§8）。

### 5.2 M4.1 编译器触点与实施步骤

1. **typeck**（`crates/ql-typeck/src/typing.rs:6101` 附近）：在数值判定前插入内建特化：`(Ty::String, Ty::String, Add)` → 返回 `Ty::String`；删除 `:6113-6116` 的 concat 专用 note（改到错误分支外的提示）。
2. **MIR**（`crates/ql-mir/src/operand.rs:65`，`crates/ql-mir/src/lower.rs:2315` 附近）：新增 `Rvalue::StringConcat { left: Operand, right: Operand }`；在 lower 的 Binary 分支按 typeck 的 static 判定改走新变体；同步所有 `match Rvalue` 的穷举位置（编译器会强制列出）。
3. **codegen**（`crates/ql-codegen-llvm/src/emitter/mod.rs:4863` 附近）：实现 `StringConcat`——按 String 布局 `{ptr, len}` 取值、`malloc(total_len)`（空结果对齐 `concat_text` 行为）、两次 `memcpy`、构造聚合值；`:5244` 的声明注入模式追加 `malloc`/`memcpy`（按需去重）。
4. **borrowck**（`crates/ql-borrowck/src/analyze.rs:1587-1606`）：把 `StringConcat` 的两个操作数登记为移动（`MoveReason::MoveDroppableValue`），P2 前 String 为 Copy 时该登记不应报错（需实做时验证 Copy 类型的移动登记路径）。
5. **文档**：本文档 + §10.3 清单。

> 备选（不推荐）：MIR 复用 `Rvalue::Binary`，codegen 反推操作数类型。`Operand` 不带类型（`operand.rs:32-35`），反推要遍历 locals/常量，脆弱且与 place/投影复杂度叠加；显式变体也让 borrowck 的移动登记有明确挂点。

### 5.3 M4.2 协议白名单设计

- **内建协议表**（typeck 内，`crates/ql-typeck/src/` 新模块）：协议名 → `{ 方法名, 参数, 返回 }` 的**代入模板**：`X` = impl 目标类型。例如 `Add = { "add", (X, X) -> X }`、`Lt = { "lt", (X, X) -> Bool }`。
- 写法：`extend Pair { fn add(self, other: Pair) -> Pair }`（沿用 M1 已接通跨包的 `extend`），或 `impl Add for Pair { fn add(self, other: Pair) -> Pair }`（若协议名可作普通 trait 名使用则更自然；二者择一，见 §11）。
- 校验：签名逐项与模板代入结果比对；不匹配给出**字面 diff**（"参数 2 应为 `Pair`，实际 `Int`"）。
- lowering：typeck 解析出具体 impl → MIR 生成 `Rvalue::Call{ callee: FunctionRef::TraitMethod/ExtendMethod 具体化 }`（p10 路径），codegen **零改动**。
- 诊断优先级：内建类型内建运算符 > 协议 impl > 报错（"type `Pair` does not implement `Add`; add `extend Pair { fn add(self, other: Pair) -> Pair }`"）。
- `.qi`：`crates/ql-project/src/render.rs` 记录协议 impl（方法签名），跨包 `extend` 走 M1 既有可见性规则；需加"协议 impl 变更 = 接口变更"的兼容检查。
- 与 M2 的关系：不新增 trait 语法，不依赖 M2 合入；但 M2 合入后 codegen 会新增 bound 派发路径，M4.2 必须保证"具体类型调用"在两条路径下都正确（双跑测试）。

---

## 6. 分期、最小可行集与工作量

### 6.1 最小可行集（M4.1）

> 定义：**在单文件与项目两种模式下，`"a" + "b"` 都能编译并得到正确的新字符串，且不引入任何跨里程碑硬依赖、不改变数值运算符语义。**

| 工作项 | 触点 | 估时 |
| --- | --- | --- |
| typeck 放行 `String+String` + 删除旧 note | `typing.rs:6101-6116` | 1 天 |
| MIR `Rvalue::StringConcat` + lowering | `operand.rs:65`、`lower.rs:331/2315` | 2–3 天 |
| codegen 发射 malloc/memcpy + 声明注入 | `emitter/mod.rs:4863/5244` | 2–3 天 |
| borrowck 移动登记（P2 前置对齐） | `analyze.rs:1587-1606` | 1–2 天 |
| 测试：typeck 单测反转 + pass/fail fixtures + project 模式等价断言 | `crates/ql-typeck/tests/`、`fixtures/codegen/`、`tests/codegen/` | 2–3 天 |
| 文档（本文档 + §10.3 清单） | `docs/` | 1 天 |

改动量：**约 450–650 LOC / 8–10 个文件**；1 人 **1.5–2 周**（含评审与全量回归）。

### 6.2 M4.1b：`+=`（可选，与 M6 P2 同窗）

`lexer`（`+=` token）+ `ast`（`CompoundAssign` 或 parser 解糖）+ `parser` + `ql-fmt`（保留 `+=` 打印）+ `mir lower`（简单 place 赋值）+ 诊断 + 测试，**约 150–250 LOC / 3–5 天**。硬依赖 M6 P2（旧串析构），否则每次 `+=` 泄漏一个块。

### 6.3 M4.2：用户类型协议 + Index 只读

| 工作项 | 估时 |
| --- | --- |
| 内建协议表 + impl 签名代入校验 + 解析/诊断 | 1.5–2 周 |
| MIR lowering 到具体 trait 方法调用（`Add`/`PartialEq`/`Ord`） | 3–5 天 |
| `Index` 只读协议 + typeck 索引解析 | 1 周 |
| `.qi` 协议 impl 记录 + 跨包可见性 | 3–5 天 |
| 测试（协议正/反例、跨包、索引、回归）+ 文档 | 1–1.5 周 |

改动量：**约 1300–1800 LOC / 12–16 个文件**；1 人 **3–5 周**（若 M2 同期合入，评审与回归成本上浮 30%）。

---

## 7. 与其它里程碑的依赖与冲突矩阵

| 里程碑 | 状态 | 对 M4 的影响 | 结论 |
| --- | --- | --- | --- |
| **M1** extend 跨包方法发现 | `720aadbe` 已合入 | p13b：项目模式 `concat` 可用；M4.1 不依赖；M4.2 的 `extend` 协议 impl 依赖其可见性规则 | 无冲突，复用 |
| **M2** trait 静态派发 | 分支 `d73a880f` 未合入；基线内联 bound 可用、`where`/默认方法失败 | M4.2 **不硬依赖**（走具体类型方法调用）；但 M2 会新增 `trait_dispatch.rs` 派发路径，M4.2 的 lowering 必须在两套路径下测试 | 建议 M2 先合入后启动 M4.2；M4.1 不受影响 |
| **M6** 析构/所有权 | 持续设计；P2 未落地；重赋值析构旧值已修 G7 | `String + String` 按值消耗操作数：P2 后是移动，M4.1 的 borrowck 登记提前对齐；`+=` 依赖 P2 | M4.1 可先行；M4.1b 与 P2 同窗 |
| **M3**（未在本任务范围） | — | 本 RFC 未涉及 | — |

**具体冲突点**：

1. M2 与 M4.2 的"派发入口"重复：M2 在 codegen 层抽象 bound 派发，M4.2 在 typeck 层解析具体 impl——建议 M4.2 只做"具体类型方法调用"（p10 已支持），把抽象派发留给 M2，两者在同一 MIR `Rvalue::Call` 上汇合。
2. M6 P2 与 M4.1 的 ownership：`StringConcat` 消耗操作数，P2 后必须移动；M4.1 若不在 borrowck 登记移动，P2 落地当天 `+` 全部报"cannot copy"（M4.1 测试矩阵应包含 P2 后的 borrowck 用例，可先写 ignored 测试）。
3. M4.2 的 `Index` 返回"值"与 M6 的引用/所有权方案：M6 若引入引用返回，M4.2 的 `index -> Element` 需升级为 `-> &Element`；本 RFC 已在 §10.4 记为迁移点，并要求 `Index` 首期只承诺 Copy 元素。
4. M1 与 M4.2 的可见性：协议 impl 若只通过 `extend` 提供，跨包时依赖 M1 的规则；若用 `impl Trait for` 提供，则依赖 `.qi` 的 impl 记录（`render.rs`，M1 已改过该文件，需协调写权限）。

---

## 8. 非目标（明确不做）

1. 数值运算符统一重构（保持内建数值路径，避免牵动全部 codegen 测试）。
2. `IndexMut`/索引赋值 `v[i] = x`（需 MIR place 模型 + 旧值析构；M4.3 或 M6 后）。
3. 引用返回 / `&T` 索引（`index -> &Element`），语言当前无引用返回。
4. `Self`/关联类型/方法级泛型/`dyn` 运算符派发（trait 机制扩张，属 M2+）。
5. 泛型算术 `T + T`（保持报错；属 M2b/M2 泛型能力）。
6. 混合类型运算符 `Int + MyType`、字面量自动转换、`as`/`From` cast。
7. `String` 的 `s[i]` 索引语义（字节 vs 字符）与索引赋值。
8. `for item in UserType`（迭代协议，归 M2b）。
9. 运算符自定义优先级/结合性/自定义符号。
10. 用户覆盖内建结构相等（§5.1.3 决定不支持覆盖；如需自定义相等用普通方法）。

---

## 9. 测试要求

### 9.1 M4.1 必测

1. **typeck 单测**（`crates/ql-typeck/tests/string_concatenation.rs` 反转）：
   - `String + String` 无诊断、返回 `String`；
   - `Int + Int` 无诊断（不回归）；
   - `String + Int`、`Int + String`、`&String + String` 仍报原文本（含 note 变体）；
   - `String + String` 在泛型上下文（`T` 未知）不误放行。
2. **codegen pass fixture + IR 金样**（`fixtures/codegen/pass/string_plus.ql` → `tests/codegen/pass/string_plus.ll`）：覆盖空串×空串、空串×非空、非空×空串、长串（≥1KB）、`+` 链；IR 断言 `malloc`/`memcpy` 声明与调用、长度常量折叠。
3. **codegen fail 金样**（`fixtures/codegen/fail/string_plus_int.*` + `tests/codegen/fail/`）：错误文本 + note 定格。
4. **CLI 集成**（`crates/ql-cli/tests/`）：单文件模式 `"a"+"b"` 运行正确；项目模式同文件可用；项目模式断言 `("a" + "b") == "a".concat("b")`（跨实现等价，参照 `executable_examples`）。
5. **回归**：`cargo test -p ql-typeck -p ql-mir -p ql-borrowck -p ql-codegen-llvm -p ql-cli` 全绿；`fixtures/`（235 个 `.ql`）快照无意外变化；`tests/ui` 无变化。
6. **诊断快照**：全仓搜索旧错误文本（`expects numeric operands` 相关 `.stderr`/单测），确保只剩"非法组合"的用例（实测基线 fail 金样中 0 个命中该文本，风险主要在 typeck 单测）。

### 9.2 M4.1b 必测

- `+=` 解糖后 IR 与 `a = a + b` 一致；`arr[0] += 1` 报"索引赋值不支持"；`ql-fmt` 往返保留 `+=`；
- P2 后：`+=` 不泄漏（配合 M6 的析构计数/泄漏检测）、`a += b` 后 `a` 仍可用（G7 重赋值析构旧值）。

### 9.3 M4.2 必测

- 协议正例：`Add`/`Sub`/…/`PartialEq`/`Ord` 各一个类型，`a+b`/`a<b`/自定义相等（opt-in）编译运行正确；
- 协议反例：缺 impl、签名不符（参数/返回类型）、可见性不足（未 import）、跨包 impl（`.qi`）；
- 泛型上下文中的协议调用（与 M2 的 bound 派发交叉）；
- `Index` 只读：Copy 元素、越界行为、非 Copy 元素文档警告、`v[i] = x` 明确报"不支持索引赋值"；
- 回归：数值/`String`/结构相等等 p03–p09 全部不变。

**2026-12-07 实施记录（M4.2b）**：上面第 1、2、5 条已覆盖——比较协议与算术协议的类型规则、跨包 `.qi`/bridge 两条通道正例、签名/可见性/保留名反例、泛型上下文（M4.2a 的 `Pair[Int] + Pair[Int]` 实例化）、数值与 `String + String` 回归均不变。`==`/`!=` 按 §5.1.3 决定不实现（`op_eq`/`op_ne` 报 reserved）；`Index` 只读仍未实现。测试入口见 §2.6。

---

## 10. 迁移与影响面

### 10.1 用户可见变化

- 新增能力：`"a" + "b"`（M4.1）、用户类型运算符（M4.2）、`+=`（M4.1b，可选）、用户类型索引读（M4.2）。
- 错误文本变化：`String + String` 的错误消失（属于修复）；`String + Int` 等非法组合的错误保留；M4.2 新增协议缺失诊断。
- 破坏性：无（都是此前报错/解析失败的语法获得语义；`==`/`<` 现状不变）。唯一例外是若 M4.2 决定允许协议覆盖内建相等——本 RFC 已列非目标（§8.10）。

### 10.2 诊断文本

| 场景 | 基线（实测） | M4 后 |
| --- | --- | --- |
| `String + String` | `binary operator '+' expects numeric operands, found 'String' and 'String'` + concat note | 已实现（M4.1，2026-12-07）：无诊断，结果为新分配的 `String`（`malloc` + 两次 `memcpy`） |
| `String + Int` | 同上 + note | 保留原文本 ``binary operator `+` expects numeric operands, found `String` and `Int```，note 已随 `String + String` 放行删除（实测无 note）；`Int + String` 同 |
| `Pair + Pair` | `binary operator '+' expects numeric operands, found 'Pair' and 'Pair'` | 已实现（M4.2a）：``binary operator `+` is not defined for `Pair``` + 可复制的 ``fn op_add(self, other: Pair) -> Pair`` note |
| `Pair < Pair` | `comparison operator '<' expects compatible numeric or string operands, found 'Pair' and 'Pair'` | 已实现（M4.2b）：``binary operator `<` is not defined for `Pair``` + 可复制的 ``fn op_lt(self, other: Pair) -> Bool`` note（返回类型必须是 `Bool`） |
| `v[i]`（用户类型） | `indexing is not supported on type ...; only arrays and tuples are indexable` | M4.2：提示 `index` 协议 |

### 10.3 需同步更新的文档（实施时）

| 文档 | 位置 | 改动 |
| --- | --- | --- |
| `docs/design/stdlib-api.md` | `:651` | `+` 支持 String；`concat` 保留（是否 deprecated 见 §11） |
| `docs/design/stdlib-api-guidelines.md` | 阶段 5 | 状态改为"M4.1 落地" |
| `docs/design/ergonomics-mechanisms.md` | §4.1–4.7 | 按本 RFC 修订（§2.3 的两处冲突） |
| `docs/design/builtin-methods.md` | `:234` | 指向本 RFC |
| `docs/design/standard-library.md` | `:387/:390/:400` | 更新 `+`/`<` 现状 |
| `docs/design/trait-mechanism.md` | §9 附近 | 记录"M4 内建协议白名单"与未来 `Self` 收敛 |
| `docs/roadmap/current-supported-surface.md` | 全文相关行 | M4 能力表更新 |

**2026-12-07 实施记录**：M4.1 落地时已同步 `docs/design/stdlib-api.md:651`（`concat` 行注明 `+` 已支持、`concat` 保留）、`docs/design/ergonomics-mechanisms.md` §4.2（`String + String` 的实际口径改为编译器内建 lowering，不再是 `String.concat` 方法派发）、`docs/roadmap/current-supported-surface.md`（能力表与 `String` 段）。其余文档项（`stdlib-api-guidelines.md` 阶段 5、`builtin-methods.md:234`、`standard-library.md`、`trait-mechanism.md` §9）随 M4.2 一并处理。

### 10.4 性能与后续迁移点

- M4.1 每个 `+` 一次分配 + 两次 `memcpy`，与 `concat` 等价；不做 `+=` 的原地 `reserve` 优化（需所有权语义，M6 后）。
- `Index` 返回值在 M6 引入引用返回后需要升级为 `-> &Element`（破坏性迁移点，写进 M6 风险清单）。

---

## 11. 待 lead 决策项

1. **`+=` 的发布窗口**：M4.1b 与 M6 P2 同窗（推荐），还是提前并接受泄漏（不推荐）。
2. **`concat` 是否标 deprecated**：建议暂不标，M4.1 后文档并列 `+` / `concat`，观察使用后由 M4.2 决定。
3. **M4.2 协议形态**：`extend Type { fn add(...) }`（推荐，复用 M1 跨包可见性）还是 `impl Add for Type`（更接近 Rust，但需 trait 声明与 `.qi` impl 记录）。**已落地（M4.2a/b）**：采用 `extend`/`impl` 里的前缀协议方法，见 §2.5/§2.6。
4. **大小比较协议**：统一 `cmp` 返回枚举，还是逐个 `lt`/`le`/`gt`/`ge`（推荐后者：与现有 `<` 语义一一对应，诊断简单）。**已落地（M4.2b）**：逐个 `op_lt`/`op_le`/`op_gt`/`op_ge`，返回 `Bool`，见 §2.6。
5. **M4 与 M6 的排期**：M4.1 可在 P2 前；M4.2 建议在 M2 合入 + M6 P2 之后，还是与 M2 并行。
6. **task-172 口径更新**：按 §2.2 修订"结构/枚举相等报错"的旧描述（建议更新）。
7. **`String + Int` 的 note 文本**：保留"要数值操作数"通用文本，还是给字符串定制提示（推荐定制，成本 1 行）。

---

## 附录 A：探针复现

```powershell
# 构建（worktree 自己的 target，不污染主树）
git -C F:\qlang worktree add F:\qlang\target\m4design\wt -b m4-operator-rfc 35c493ea
cd F:\qlang\target\m4design\wt
$env:CARGO_TARGET_DIR = 'F:\qlang\target\m4design\cargo'
cargo build -p ql-cli
$ql = 'F:\qlang\target\m4design\cargo\debug\ql.exe'

# 单文件探针（p01–p22）
& $ql check F:\qlang\target\m4design\probes\p01_str_plus.ql
& $ql run   F:\qlang\target\m4design\probes\p05_struct_eq.ql   # exit 42 = 通过

# 项目模式（p13b/p01b）
& $ql project init F:\qlang\target\m4design\pproj --name probe --stdlib F:\qlang\target\m4design\wt\stdlib
& $ql run F:\qlang\target\m4design\pproj
```

## 附录 B：文件:行号索引（基线 `35c493ea`，均为实测位置）

| 主题 | 位置 |
| --- | --- |
| 二元算术诊断 | `crates/ql-typeck/src/typing.rs:6101`、`crates/ql-typeck/src/typing.rs:6113-6116` |
| 相等判定 | `crates/ql-typeck/src/typing.rs:6160-6194`、`crates/ql-typeck/src/typing.rs:292`、`crates/ql-typeck/src/types.rs:1163` |
| 比较诊断 | `crates/ql-typeck/src/typing.rs:6213` |
| 索引/索引赋值 | `crates/ql-typeck/src/typing.rs:2887`、`crates/ql-typeck/src/typing.rs:6372` |
| `+=` 词法/AST/fmt | `crates/ql-lexer/src/lexer.rs:163`、`crates/ql-ast/src/expr.rs:128-149`、`crates/ql-fmt/src/exprs.rs:149-166` |
| MIR rvalue/lowering | `crates/ql-mir/src/operand.rs:32-65`、`crates/ql-mir/src/lower.rs:331`、`crates/ql-mir/src/lower.rs:2315` |
| codegen 二元/声明注入/String 比较 | `crates/ql-codegen-llvm/src/emitter/mod.rs:4863`、`:5244-5248`、`crates/ql-codegen-llvm/src/renderer/mod.rs:7084` |
| 移动登记 | `crates/ql-borrowck/src/analyze.rs:1346`、`:1587-1606` |
| stdlib 拼接 | `stdlib/packages/string/src/lib.ql:437`、`stdlib/packages/string/src/lib.ql:51-54`、`stdlib/packages/string/std.string.qi:76` |
| M2 派发（未合入） | `crates/ql-codegen-llvm/src/trait_dispatch.rs`（M2 分支新增）、`crates/ql-cli/src/build_source_rewrites.rs:68`、`crates/ql-cli/src/dependency_generic_bridge/rendering.rs:147` |
| trait 机制边界 | `docs/design/trait-mechanism.md:27`、`:96`、`:113` |

## 附录 C：文档冲突裁定

| # | 冲突 | 裁定（以实测为准） |
| --- | --- | --- |
| C1 | `stdlib-api.md:651`："`+` 不支持 String" | 当前事实；M4.1 后失效，实施时改为已支持并保留 `concat` |
| C2 | `ergonomics-mechanisms.md` §4.2：`String + String → String.concat` | 单文件模式方法不可见（p13），不能作为实现；改内建 lowering |
| C3 | `ergonomics-mechanisms.md` §4.2：`==/!= → PartialEq.eq/ne` | 已内建结构相等（p05/p06），不改派发；协议只在显式 opt-in（本 RFC §5.1.3） |
| C4 | `ergonomics-mechanisms.md` §4.3 行号（`typing.rs:5875/5987/2879/6146`） | 行号已漂移，实际为 `:6101/:6213/:2887/:6372`（附录 B） |
| C5 | task-172 描述"结构/枚举相等报错" | 已可用（p05/p06），M4 不做；建议更新任务口径 |
| C6 | `builtin-methods.md:234`："不做运算符重载" | 该文范围声明；M4 实施后应指向本 RFC |
