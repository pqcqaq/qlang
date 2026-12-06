# 接口与 trait 机制（RFC）

> **Status**: Proposed（待 lead 接受）　**Version**: v0.1　**Date**: 2026-12-07　**Baseline**: `a60eee2e`（开工时最新 main）
>
> 本文是 M2 的机制提案：在**当前编译器架构里**给出「能落地的静态派发最小集」，并说明它与 M1 方法自动发现、泛型单态化、`extend`/`impl` 方法解析、跨包 `.qi`/bridge、`?`/`Result`、裸机 no_std 的接口。不是「设计一个完美 trait 系统」——`dyn`、关联类型、supertrait、orphan rule 全部明确不做（§9）。
>
> 与 [`ergonomics-mechanisms.md`](ergonomics-mechanisms.md) 的关系：该文 §2（M2 节）是**缺口与排期**的审计（M2a/M2b、XL 6–10 周）；本文把 M2a 收敛成**可执行分片**（S1/S2/S3），把 codegen 的最小改动、`.qi` 过渡方案、诊断与验收补到 file:line。两文冲突时以本文的机制细节为准，排期以该文为准。
>
> 关键词 MUST / MUST NOT / SHOULD / MAY 按 RFC 2119 解释。验收层：`[UI]` = `tests/ui` 诊断负例；`[IR]` = `tests/codegen/pass/*.ll` IR 金样；`[EXE]` = `cargo test -p ql-cli --test executable_examples`；`[CROSS]` = 跨包 fixture（`tempfile` 构造的依赖工程，见 `crates/ql-cli/tests/project_run_dependency_*`）；`[Sx]` = 阶段验收。
>
> 事实基线：本地复核 **实测于 2026-12-07**，探针在 `target/m2/probes/`（42 个 `.ql`，不进仓库），所有行为结论来自 `ql.exe check|run|mir` 实跑；行号在 `a60eee2e` 树上逐条复核。`a60eee2e` 是开工时 main 的 HEAD（2026-12-07 01:04）；本文写作期间 main 已推进到 `ec2bb7fd`，推进内容与 trait 无关。
>
> **落地状态（M2-S1，2026-12-07）**：S1 已实现，但派发点与 §4.1/§5.1 的提案**不同**——MIR lowering 每模块只 lower 一份泛型体（receiver 还是 `Ty::Generic`），具体接收者类型要到 codegen 的单态化阶段才存在，所以解析放在 `ql-codegen-llvm` 的实例化层：新增 `crates/ql-codegen-llvm/src/trait_dispatch.rs`（按「实例化 receiver 类型 + 方法名」在 HIR 里找 `impl`/`extend` 方法），在 `emitter/mod.rs` 的签名构建前把 bound 调用改写到具体 `FunctionRef`（`TraitMethod` → `ImplMethod`/`ExtendMethod`），并对新解析出的方法补做可达性遍历；`renderer/mod.rs` 的调用点用同一张解析表。`FunctionRef` 形状、emitter 分发、ABI、符号命名均未改，无 vtable/间接调用。探针：`p06/p16/p19/p32/p37/p42` 转绿（S1），`p17/p34/p35`（bound + 默认方法 → forwarder 副本，§5.6）也转绿；`p08`（泛型 `impl` 的默认方法，无 forwarder 副本）当时仍按内部诊断拒绝，属 S2 残留。验证见 `tests/codegen/pass/trait_bound_*.ll`（`[IR]`）、`ramdon_tests/executable_examples/122_*/123_*`（`[EXE]`）。
>
> **落地状态（M2-S2，2026-12-07）**：S2 的 forwarder 部分已实现——`crates/ql-cli/src/trait_default_method_forwarders.rs` 不再跳过泛型 impl，而是按「方法名 + 实例化接收者类型」把未重述的默认方法复制成泛型 `extend [T] Pair[T]`（带 bound 时 `extend [T: Named] Pair[T]`）块；codegen 单态化对每个实例化接收者各发一份副本（符号 `...__inst_Int` / `...__inst_Bool`），bound 调用与具体类型直调都落到对应副本的 `call`，副本体内的方法链同样直调，无 vtable/间接调用。`p08` 转绿（build ok / run exit 2）；`tests/codegen/fail/trait_generic_impl_default_method_build.*` 残留诊断金样已删除，改由 `tests/codegen/pass/trait_generic_impl_default_method.ll`（`[IR]`）与 `ramdon_tests/executable_examples/124_*`（`[EXE]`，exit 42）锁定。仍留给后续分片的是泛型 impl **自身**方法的 receiver 签名涉及 `T` 时的单态化限制（`monomorphization.md:96`），与默认方法副本无关。

## 1. 决策摘要

**结论**：先在**单包内**上线「声明 + `impl` + 泛型约束静态派发 + 默认方法」的最小集；派发点**最终落在 codegen 单态化层**（§4.1「落地修订」：MIR lowering 看不到具体 receiver 类型），codegen 仍只认具体 `FunctionRef`；跨包与内置类型 `impl` 作为独立分片，`?`/`for` 只留接口不在本轮实现。倾向先上最小版：**是**（理由与 exact scope 见 §2.4）。

| 项 | 决定 | 需求 |
|---|---|---|
| 分发方式 | **只静态分发**；无 `dyn`、无 object-safe、无 vtable、无运行时白盒 | T-01/§9 |
| 派发点 | ~~在 **MIR lowering** 把 bound 上的 trait 方法调用替换为具体 `impl`/`extend` 方法~~ **落地修订**：在 **codegen 单态化层**按实例化 receiver 类型解析（`FunctionRef` 不变，只换 target；无 vtable/间接调用） | T-02/§4.1 |
| 最小集（S1+S2） | 单包内；`[T: Trait]` 与 `where T: Trait`；`self`/`var self`/`move self` receiver；默认方法可用 | §2.4 |
| 默认方法 | forwarder 复制成 `extend Type` 块；bound 调用（S1）与泛型 impl 的默认方法（S2）都落到这份副本 | T-05/§5.6 |
| 内置类型 `impl`（`impl Display for Int`） | **v1 不做**（typeck 的 `implements_trait` 只认 `Ty::Item`）；列入 S3，是 `Display` 的前提 | T-06/§7 |
| 泛型 `impl on 泛型类型`（`impl Trait for Pair[T]`） | 不在 v1；交给单态化后续分片，现状 check 通过、build 拒绝 | §4.1 |
| 跨包 trait | **M2-S3 已落地（2026-12-07）**：`.qi` v1 增 trait 默认体与 `impl Trait for Type` 记录（可选段，头不变），消费方 bridge 复制默认体成 `extend` 块或写 `impl` 标记；旧 v1 产物继续可读 | T-08/§5 |
| 标准 trait | 机制落地后 stdlib 加 `Display`/`Error`；`Iterator` 与 `for` 解糖等 M2b | T-10/§8 |
| 不做 | `dyn`、关联类型、supertrait、`Self`、`impl for 内置类型`（v1）、方法重载、orphan rule、自动派生 | §9 |

最小的静态派发目标程序（S1 验收形态）：

```ql
pub trait Named {
    fn name(self) -> Int
}

struct User { id: Int }
impl Named for User {
    fn name(self) -> Int { return self.id }
}

fn show[T: Named](value: T) -> Int {
    return value.name()   // 解析到 trait 声明；实例化后直接调用 impl 方法
}

fn main() -> Int {
    return show(User { id: 7 })  // 7，且 .ll 里没有间接调用
}
```

今天这条程序 `ql check` 通过、`ql build` 失败（`function `name` has no body to lower`，探针 `p06_bound`/`p16_where_bound`）——本文全部设计只为把「check 通过、build 失败」这处缺口收掉。

## 2. 语义与语法（最小集）

### 2.1 已实现的表层语法（不是本 RFC 发明）

`docs/design/syntax.md:365-391` 已写：已实现 `trait` 声明、默认方法体、`impl Trait for Type`。语法由 `crates/ql-parser/src/parser/item.rs:280`（`parse_trait`）与 `:316`（`parse_impl`）解析，AST 为 `TraitDecl{visibility,name,name_span,generics,methods}`（`crates/ql-ast/src/items.rs:203-209`）与 `ImplBlock`（`:213`）。因此本文**不改 parser**（除了不在本轮的 supertrait/关联类型）。

约束的两种写法都已在 typeck 落地：

```ql
fn show[T: Named](value: T) -> Int { return value.name() }
fn show2[T](value: T) -> Int where T: Named { return value.name() }
```

- `[T: A + B]` 多上界可解析、可做调用点检查（`p37_multi_bound` check ok），失败在 codegen。
- 方法 receiver 三种（`self` / `var self` / `move self`）都被 `trait_impls` 的签名比较接受；`syntax.md:367-387` 的例子用的就是 `var self`。
- 语义上 trait 方法声明与 impl 方法按**名字 + receiver kind + 参数类型/个数 + 返回类型**逐项比对（`crates/ql-typeck/src/trait_impls.rs:180` `check_methods`，比较失败走 `:424` `render_signature` 生成人读签名）。

### 2.2 静态派发语义（本 RFC 定义）

对 `value.method(args)`，当 `value` 的静态类型是**受约束的泛型参数** `T`（`T: Trait` 或 `where T: Trait`）时：

1. **解析**（已实现）：方法解析到该 trait 声明里的方法，类型检查器给调用点记 `MethodTarget{item_id: trait_item, method_index}`（`crates/ql-typeck/src/typing.rs:1085` `bound_method_target`、`:4255` `check_member` 的泛型分支）。类型检查阶段不要求 `value` 的具体类型已知，这正是「`ql check` 不为最终构建不出来的程序亮绿灯」的实现方式（`type-system.md:76`）。
2. **实例化**：单态化时 `T` 被替换为具体类型 `X`；若 `X` 在该 trait 上有唯一 impl，则调用 MUST 编译成对 `impl` 方法的**直接调用**（`FunctionRef::ImplMethod`），接收者沿用现有 `args[0]` 约定；若 impl 用默认方法（未重述），则调用 MUST 落到默认方法体的那份副本（现有 forwarder 生成的 `extend X` 方法，见 §5.6）。
3. **失败**：若 `X` 没有实现该 trait，MUST 在 `check` 阶段报错（已实现：`typing.rs:4028` `check_call_bounds`、`:4139` `implements_trait`，实测 `p07_bound_unsat`），MUST NOT 推迟到 build。若 impl 存在但方法找不到，属 impl 完整性错误（`trait_impls.rs:47` `check_module`，实测 `p02_missing`/`p03_sig`）。
4. **运行时形状**：MUST NOT 出现间接调用、跳表、vtable、装箱或分配；派发完全在编译期完成。裸机（`Platform::is_bare_metal()`，`docs/design/platforms.md:90`）与宿主得到同一种 IR 形状，不新增 ABI 符号（`platforms.md:15-16` 的 `PlatformSpec` 不感知 trait）。

一句话：**trait 只影响「调用哪个函数」，不影响「值怎么表示」**。`X` 的布局、`Result`/`Option` 的表示、fiber 栈、ABI v1.3 全部不变。

### 2.3 现状支持矩阵（2026-12-07 实测）

| 能力 | 现状 | 证据 | 本轮目标 |
|---|---|---|---|
| `trait` 声明 / 默认体 / `impl ... for` | ✅ | `syntax.md:365-391`；`p01_basic` exit 7、`p05_default` exit 42 | 保持 |
| impl 完整性（缺方法/签名/重复） | ✅ check 拒绝 | `p02_missing`/`p03_sig`/`p04_dup` | 保持 |
| 具体类型上直接调 trait 方法 | ✅ | `p01_basic`、`p30_enum_impl`（exit 1，无诊断） | 保持 |
| 默认方法经具体类型调用 | ✅（单包；forwarder 复制成 `extend`） | `p05_default`；`syntax.md:389` | 保持 |
| 约束语法 `[T: A + B]` / `where` | ✅ 解析 + 调用点检查 | `p37_multi_bound` check ok；`p07_bound_unsat` 精确诊断 | 保持 |
| 泛型体内 bound 方法解析 | ✅ typeck | `typing.rs:1085`/`:4255`；探针全在 check 阶段 ok | 保持 |
| **泛型体内 bound 方法 codegen** | ✅ **S1+S2 已落地**（2026-12-07） | `p06/p16/p19/p32/p37/p42` `ql run` 成功；`p17/p34/p35`（默认方法经 bound）S1 转绿；`p08`（泛型 impl 的默认方法）S2 转绿（run exit 2）；`trait_bound_*.ll` / `trait_generic_impl_default_method.ll` 金样锁定直调 | 保持 |
| 泛型 impl（`impl[T] Trait for Pair[T]`） | **部分**：receiver 实例化为具体类型且方法体不依赖 `T` 时可用（`p26_generic_impl_own_method` check ok / run exit 1）；receiver 或签名涉及 `T` 时 build 拒绝（`monomorphization.md:96`：`does not support receiver parameter type T`）；**S2 起** `impl` 未重述的默认方法由 forwarder 复制成泛型 `extend [T] Pair[T]` 块并逐实例单态化（`p08` run exit 2）；自身方法仍受上述单态化限制 | `monomorphization.md:96`；`p26`；`p08`；`tests/codegen/pass/trait_generic_impl_default_method.ll` | 单态化分片（M3） |
| `impl Trait for 内置类型`（`Int`/`String`） | ❌ | `p39_impl_builtin`/`p43`/`p44`：`unknown member` | S3 |
| 跨包 trait 实现（`impl Trait for DepType`，含默认方法） | ✅ **M2-S3 落地**：直接调用 / `fn f[T: Named]` bound 调用 / 消费方本地类型 impl 依赖 trait / `impl[T] Named for Pair[T]` 均 `ql run` 成功 | project 级探针（dep+consumer，6 形状）；`crates/ql-cli/tests/project_run_dependency_trait_default_methods.rs`（6 passed）；`ramdon_tests/executable_examples/132_cross_package_trait_default_method`（exit 42） | 保持 |
| 依赖包带默认方法的 trait | ✅ **M2-S3 落地**：库构建通过，`.qi` 记录默认体；消费方按 `.qi` 复制定制 | 同上；`dep.qi` 内含 `pub trait Named { fn name(self) -> Int { return 7 } }` | 保持 |
| 跨包声明 trait + 本地 impl + 本地泛型调用 | ✅ 直接调用 | `ergonomics-mechanisms.md:103`（appCrossTrait exit 5） | 保持 |
| `Self` 返回 / supertrait / 关联类型 / `dyn` | ❌ 语法或检查层拒绝 | `p28_self`/`p36_self_return`、`p31_super`、`p21_enum_impl` | 不做（§9） |
| 枚举 `impl Trait for Enum` + 直接调用 | ✅ 直接调用 | `p30_enum_impl` exit 1 无诊断 | 保持 |

### 2.4 最小版本的 exact scope（任务第 4 问）

**倾向：是，先在单包内上线「静态派发 + 无关联类型」的最小版本**，再谈跨包与 `Iterator`。理由：

- 缺口是精确的一处（codegen 拒绝 bound 方法），typeck 已有的解析/校验/诊断全部可复用，投入产出比最高；
- 跨包与内置类型 `impl` 会牵动 `.qi` 格式与 typeck 的 impl 表来源（`typing.rs:4537`/`:4665`），与 M1「接口方法表」改造是同一批触点，合并做只付一次成本（S3）；
- `Display` 只有在内置类型 `impl` 之后才成立（`print(42)`），所以 stdlib 的「收益兑现」本来就晚于最小集一步，不构成阻塞。

最小版本 exact scope（MUST 全部满足才算 S1+S2 完成）：

1. 作用域：**单包内**（同包 trait 声明 + 同包 impl + 同包泛型函数/方法调用）。
2. 语法：`trait` 带方法签名与可选默认体；`impl Trait for 具名类型`；`[T: A]`、`[T: A + B]`、`where T: A`；receiver 为 `self`/`var self`/`move self`。
3. 分发：仅静态；泛型体里的 bound 方法调用在实例化后直接调 impl（或默认方法副本）；禁止任何运行时派发结构。
4. impl 完整性：缺方法、签名不符、重复 impl 都在 check 期拒绝（现状保持）。
5. 明确**不在**最小版本：跨包、内置类型 impl、泛型 impl、`Self`、supertrait、关联类型、trait 对象、方法级泛型、trait 方法重载。
6. 验收信号（全部通过才算完成）——**S1 状态（2026-12-07）**：
   - `p06_bound` / `p16_where_bound` / `p19_multi_bound` / `p32_transitive` / `p34_default_via_bound` / `p35_where_bound` / `p37_multi_bound` / `p42_multi_arg` 八个历史探针 `ql run` 全部成功 ✅（exit `6/6/3/9/7/9/5/21`，S1 前全部 build 失败）；
   - 新增 `[IR]` 金样 ✅：`tests/codegen/pass/trait_bound_static_dispatch.ll`、`trait_bound_default_dispatch.ll`（`__inst_User`/`__inst_Pair` 实例化里是 `call i64 @..._name(...)` 直接调用，无间接调用、无 `TraitMethod` 残骸；默认方法副本只有一份）；
   - 现有 trait 测试（`crates/ql-typeck/tests/trait_impls.rs`、`trait_default_methods.rs`、`crates/ql-cli/tests/check_command_trait_bounds.rs`）零回归 ✅；
   - `[EXE]` ✅：`ramdon_tests/executable_examples/122_sync_trait_bound_static_dispatch.ql`、`123_sync_trait_bound_default_dispatch.ql`（exit 42）。

工作量预估：**S1 3–4 人日 + S2 2–3 人日**（不含跨包），与 apidoc 的「M2a 3–5 周」口径一致的下沿。

## 3. 与 `extend` / M1 方法自动发现的关系与优先级

### 3.1 三个机制是正交的

| 机制 | 回答的问题 | 现状 |
|---|---|---|
| `impl` | 「这个类型**固有**属于它自己的方法」 | 已落地，归 `select_method_target(Impl)` |
| `extend` | 「在**别处**给已有类型加方法」（含内置类型） | 已落地，归 `select_method_target(Extend)`；M1 让跨包也可见 |
| trait | 「按**能力**写代码：`T: Named` 时调 `value.name()`」 | 声明与具体分发可用，泛型分发缺 codegen（本文） |

M1（`use 类型` 带出方法）改的是**可见性/导入**（`ergonomics-mechanisms.md` §1）；M2 改的是**按能力分发**。M1 落地前后，M2 的语义都不变：trait 方法仍然按「上界声明」解析，impl 方法仍然先于 extend。

### 3.2 解析优先级（现状实现，RFC 建议冻结为规范）

具体名义类型上的成员查找顺序（`crates/ql-typeck/src/typing.rs:4537` `select_member_target`）：

1. 本模块 `impl` 块里的同名方法（`:4665` `select_method_target(Impl)`）；
2. 本模块 `extend` 块里的同名方法（同一函数，`Extend` 分支）；
3. trait 默认方法（`:4606` `select_trait_default_method`，仅当 impl 未重述该方法）；
4. struct 字段。

非名义类型（内置类型/数组/元组/指针/函数值）只走 extend（`:4537-4605` 的 `supports_extend_methods`），这也是 `p43_builtin_direct`/`p44_string_impl` 报 `unknown member` 的原因。泛型参数没有 impl/extend 可查，只查上界（`:1085`）。

M4.2a 的算术操作符协议直接复用这张表：`a + b` 在 typeck 命中「左右同一个具名类型」后调用同一个 `select_member_target` 找 `op_add`（当前 `crates/ql-typeck/src/typing.rs:4992`；协议入口是同一文件 `:4377` 的 `check_operator_protocol`），所以 impl > extend 的优先级与普通方法逐条一致，没有独立的操作符注册表，也没有运行时间接调用 —— MIR 把它降成一次普通方法调用（`crates/ql-mir/src/lower.rs:2394` 的 Binary 臂 → `Rvalue::Call`）。内建数值、指针与 `String + String` 在查表之前返回；`==`/`!=` 与 `+=` 不经过协议（2026-12-07 实测）。trait 默认方法作为协议方法体的那条路径本切片没有验证，仍受 §4.1 记录的 trait 方法 codegen 缺口限制。

RFC 建议把上述顺序写进 `syntax.md`/`type-system.md` 并冻结；两条具名冲突规则：

- `impl` 与 `extend` 同名同签名时**impl 优先**（`p18b_extend_vs_impl` run exit 10，印证 impl 胜出；精确规则待用一条 `[UI]` 固化）；
- 两个上界声明同名方法时**歧义报错而不是静默取一**（`bound_method_target` 在 2 个命中时返回 `None`，`:1085-1112`），诊断文案参考 `p11_ambiguity` 的 `ambiguous method `m` on type `S`; multiple matching methods found`。

### 3.3 不要把 trait 降级成 extend

两个理由：`extend` 表达不了「能力约束」（`fn f[T: Named]`），也表达不了默认方法体「impl 不重述即继承」的语义；而 impl 重述 + 默认体两态正是 `select_trait_default_method` 存在的意义。trait 与 extend 共享成员查找管道（同一 `select_member_target`），但不共享语义。

## 4. 与单态化、穷尽 match、`?` 的交互

### 4.1 单态化：派发必须发生在 MIR lowering，而不是 codegen

现状两套机制（`monomorphization.md`）：

- **单态化**（`crates/ql-codegen-llvm/src/mono.rs`，580 行）：处理泛型 `impl`/`extend` 方法。`ImplInstantiation{item_id, substitutions, args, receiver_ty, lengths, length_args}`（`mono.rs:22-52`）记录每个实例化；`symbolic_calls`（`:220`）与 `function_instantiations`（`:382`）在模块范围内发现实例化并改写调用点。方法在每个实例化上 lowering 一次（`mono.rs:1-9` 头注释）。
- **文本特化**（CLI 桥接，`crates/ql-cli/src/dependency_generic_bridge/*`）：只服务跨包**自由函数**（`crates/ql-cli/src/build_source_rewrites.rs:41` 只遍历 `ItemKind::Function`），不做方法（`monomorphization.md:211` 明确了它「不作为方法单态化的路径」）。

trait 方法今天为什么在 codegen 炸：bound 方法调用解析出的 target 是 `MethodTarget{item_id: trait_item, ...}`，`ql-mir/src/lower.rs:847` `method_function_ref` 把它变成 `FunctionRef::TraitMethod{item,index}`（`crates/ql-hir/src/node.rs:9-15`）；trait 方法体是**默认方法体**或**无体声明**，`ql-mir/src/lower.rs:3560` `receiver_ty()` 对 `BodyOwner::TraitMethod` 返回 `None`（`:3570`），emitter 在 `emitter/mod.rs:1346` `build_signature` 处无法给出具体 receiver，于是 `:1423` 报 `function `{}` has no body to lower`，或 `:1452` 报 `only supports receiver methods with a concrete impl/extend target type`。

**设计**：不改 `FunctionRef` 的形状，只改**解析结果**——在 `ql-mir/src/lower.rs:2937` `lower_call_components` 里，当 callee 来自 `MemberTarget::Method` 且 receiver 是泛型参数时，做一次「按实例化 receiver 类型查 impl」：

```
// 伪代码，S1 实现目标
fn resolve_bound_method(typeck, receiver_ty, target) -> FunctionRef {
    let trait_item = target.item_id;          // bound 方法指向 trait 声明
    if let Some(impl_item) = trait_impls.impl_for(receiver_ty, trait_item) {
        return FunctionRef::ImplMethod { item: impl_item, index: target.method_index };
    }
    // 默认方法：impl 未重述 → 走 forwarder 生成的 extend 方法（§5.6）
    FunctionRef::ExtendMethod { item: forwarder_item, index: ... }
}
```

关键点：

- **`receiver_ty` 已在手**：`ql-mir/src/lower.rs:3560` 的 `receiver_ty()` 对 `ImplMethod`/`ExtendMethod` 返回 impl/extend 的 target，对 `TraitMethod` 返回 `None`。S1 需要补的不是新类型，而是「在 lowering 时把泛型参数代入实例化类型后再查」——单态化本来就有 `substitutions`（`mono.rs:22-52`），实例化时的具体 receiver 类型在 `ImplInstantiation.receiver_ty` 里。
- **调用点已经带类型实参**：`Rvalue::Call{callee, args, type_arguments, length_arguments}`（`crates/ql-mir/src/operand.rs:65-110`，`type_arguments` 在 `:87`）逐调用点记录类型实参，说明「每个调用点携带实例化信息」的通道已存在，不需要新造 `Rvalue` 变体（`Rvalue::Call` 在 `crates/ql-*` 共 14 处出现，含构造点与 render；能不加就不加）。
- **impl 表查询**：typeck 侧的 impl 表在 `TraitImpls`（`trait_impls.rs:47` `check_module` 产出），目前没有 `impl_for(target_ty, trait_item)` 这样的查询 API——这是 S1 唯一需要新暴露的 typeck 接口（约 40–80 行，含「唯一性」「同类多重 impl 已被 `:306/:326` 拒绝」）。
- **why not codegen**：~~`emitter/mod.rs:6639` 的 `method_function_ref` 是纯函数（`module` + `MethodTarget` → `FunctionRef`），拿不到 typeck 的 impl 表，也不该拿（codegen 的输入应已完全定型）。派发是**语义**，属 MIR；MIR 之后 codegen 仍只认具体 receiver~~ → 见下面的「落地修订」，该判断被实测推翻。

**落地修订（2026-12-07，S1 实现后）**：派发最终放在 **codegen 单态化层**，不是 MIR；原因在 lowering 的时机：

- `ql-mir` 每模块只 lower 一份体，泛型函数体里的 receiver 还是 `Ty::Generic("T")`（`lower.rs:3560` 的 `receiver_ty()` 因此只能返回 `None`）；具体类型只存在于调用点的 `type_arguments` 和 codegen 的 `ImplInstantiation`（`mono.rs:22-52`）。在 MIR 里按 receiver 查 impl 时 `T` 还没被替换，查不到具体 `FunctionRef`。
- 唯一把 `T` 换成 `User` 的地方是 codegen 实例化：`mono.rs` 产出 `function_instantiations`/`block_instantiations`，`emitter` 为每个实例化调用一次 `build_signature`。解析放在这一步，直接复用同一份 substitutions，不必在 MIR 里再造一份实例化上下文。
- 实现没有把 typeck 的 impl 表搬进 codegen：解析在 HIR 上按「已 substitute 的 receiver 类型 + 方法名」做成员查找（`crates/ql-codegen-llvm/src/trait_dispatch.rs`）；重复 impl 在 check 期已被拒绝（`trait_impls.rs:306`/`:326`），codegen 按定义顺序取第一个匹配即可。
- `FunctionRef::TraitMethod` 仍由 MIR 产出（T-02 的「`FunctionRef` 形状不变」保持），只在 codegen 内部换成具体 `ImplMethod`/`ExtendMethod` 后再建签名、渲染；签名表与渲染 pass 共用同一张 `ItemId → resolved FunctionRef` 映射，避免两处各解析一次而走样。
- 解析出的方法可能带**自己的体**（forwarder 副本），其体里的普通直接调用也要被可达性遍历走到（否则渲染时无签名）；emitter 在解析后对这些方法补做一次 `collect_reachable_functions`，这是实现里踩到的真实坑：只解析第一跳会报 `could not pick an instantiation for this direct call`。
- 残留（S2 已解决）：`p08`（泛型 `impl` 的默认方法）当时解析不到目标、走既有内部诊断；S2 把 forwarder 扩展到泛型 impl（复制成泛型 `extend` 副本）后转绿，见 §2 落地状态与 §6。

与单态化的边界：

- 本文**不**引入方法级泛型，**不**改 `build_signature` 的拒绝（`emitter/mod.rs:1346-1440` 一带），**不**改符号命名规则——这些属于 `monomorphization.md` §8 的既有分片，M2 只消费它。
- 泛型 `impl on 泛型类型`（`impl[T] Reader for Pair[T]`）今天 check ok / build 拒（`monomorphization.md:96`）；M2 不越权处理，S2 在文档与诊断里把它标为「等单态化分片」，避免用户在 trait 上踩到同一坑时以为 M2 坏了。

### 4.2 穷尽 match：无交互

trait 不引入变体、不遮蔽 enum 的 tag，`impl Trait for Enum` 只是在枚举上挂了方法，不改变构造与 match 的形状。规则一句话：**trait 方法可以出现在 match 臂里、match 臂里可以调 trait 方法，但 trait 永不影响 match 的穷尽性检查**。`dyn`/trait object 才会引入「运行时具体类型未知」，所以它被 §9 砍掉后，穷尽 match 的语义保持 100% 现有行为（`p30_enum_impl` 直接调用 enum trait 方法 exit 1 无诊断即证）。

### 4.3 `?` 与 `Result`：接口保留，本轮不改

现状：`?` 走 typeck 的 `question_plan`，MIR 在 `crates/ql-mir/src/lower.rs:2471` `lower_question` 展开成 `TerminatorKind::Question{success_target,error_target}`；判据基于**具体 enum**（`Result[T,E]`/`Option[T]`，见 `crates/ql-typeck/src/checker.rs:93` 的 `WellKnownFallibleEnum`），**不查 trait**。所以最小集不改 `?`：`p05_default`（trait 默认方法返回 `Result`）今天就能 `?`，因为它返回的是具体 `Result`。

设计接口（本轮只写契约，不实现）：

- v1：trait 方法返回 `Result[T, E]` 时，`?` 的行为与普通函数完全相同（类型是具体 enum，不依赖 trait）；**不做** `?` 的错误类型转换（`Result[T, E1] → Result[U, E2]`），因为那需要 `From`/`Error` trait 与 `?` 解糖。
- v2（`Error` trait 落地后）：`?` 的 error 侧允许 `E: Error` 并插入转换调用；触点是 typeck 的 `QuestionPlan` 与 MIR 的 `lower_question`，届时另开分片。
- 关键约束：v1 的 `?` 语义不因 trait 的存在而变，避免 `?` 与 trait 两个未完成机制互相耦合。

### 4.4 其他交互速查

- **裸机/no_std**：静态派发零运行时符号，`platforms.md:90` 的 bare-metal 链路与 `builtins.c`（`:123`，ABI v1.3 的 freestanding memcpy/memset）不需要新增任何东西；这是 M2 能在 S1 就上裸机的依据。
- **async/`go`/fiber**：trait 调用是编译期选择，`spawn`/`go` 内部同样静态展开，不改变 `qlrt_*` ABI（`docs/design/concurrency.md` §7 的 39 个符号零变化）。
- **Drop**：`Drop` 是编译器已知 trait 名（`crates/ql-project/src/render.rs:273` 的 `trait_ty_names_drop`、`:287` `DROP_TRAIT_NAME`；`crates/ql-typeck/src/drop_impl.rs`），新标准 trait（`Display`/`Error`/`Iterator`）不得与 `Drop` 走同一条特殊通道，也不得占用该名字（§9）。
- **方法值**：trait 方法能否作为函数值（`let f = User.name`）不在 v1；现有 `MethodSelection`（`typing.rs:7668-7690`）已区分 `Method`/`AmbiguousMethod`/`Missing`，S1 只处理直接调用。

## 5. 跨包 `.qi` 与 bridge 触点

### 5.1 现状盘点

| 层 | 行为 | 证据 |
|---|---|---|
| `.qi` 渲染 | public trait 写声明、**方法签名与默认体**（S3 前只写签名） | `crates/ql-project/src/render.rs` `render_trait_signature`；`spanned_text(contents, body.span)` |
| `.qi` 渲染 | 固有 `impl` 只记录 `pub` 方法；**trait impl 恒记录**（S3 前不记录）且带重述方法体 | `render.rs` `render_impl_signature`（`is_trait_impl` 分支；Drop 例外保留） |
| 消费方 bridge | 从 `.qi` 复制 trait 默认体成 `extend Type`/`impl Trait for Type {}`（S3 新增，不再读依赖源码） | `crates/ql-cli/src/dependency_bridge_trait_default_methods.rs` |
| `.qi` 读取 | 解析为 AST Module；`// source:` 分段；头 `// qlang interface v1` | `crates/ql-project/src/interface.rs:84` `parse_interface_artifact`、`:183` `parse_interface_module` |
| 消费方 typeck | 方法查找**只扫本模块** `impl`/`extend`，`.qi` 里的 impl 不参与 | `typing.rs:4537`/`:4665` |
| bridge | 50 个 `crates/ql-cli/src/dependency_bridge*.rs` + `dependency_generic_bridge/` 37 文件，方法靠**文本镜像**；trait 默认方法面由 `dependency_bridge_trait_default_methods.rs` 负责，且**排除**实现依赖 trait 的成员以避免与 M1 导入方法表双记 | `monomorphization.md:211` 成本侧；`dependency_bridge_public_types.rs` 的 `..._excluding_traits` 候选 |
| 默认方法 | `trait_default_method_forwarders.rs:20` 把默认体复制成 `extend Type { ... }`，让「check 与 build 看同一份代码」 | `syntax.md:389`；实测 `p05_default` exit 42 |

由此（S3 前）得到与 `type-system.md:88` 一致的两个跨包缺口（S3 已按方案 B 落地，见 §5.3）：①`impl Trait for DepType` 里非 `pub` 的方法（trait 方法通常不写 `pub`）不进 `.qi`，消费方看不到；②消费方按 `[T: DepTrait]` 调依赖包类型上的 trait 方法时，既没有 impl 记录、也没有「我用到的方法需要哪些具体类型」的推导，报 `unknown member`（`app7`/`app8` 实测；且 `app7` 的报错位置 `:17` 落在 bridge 镜像出的源码里，进一步说明是文本镜像而非接口驱动）。

### 5.2 三种方案与取舍

| 方案 | 内容 | 成本 | 结论 |
|---|---|---|---|
| A. 最小（本文 S1/S2） | 跨包保持现状：不承诺依赖侧 trait 默认方法、不承诺跨包 `[T: DepTrait]`；`.qi` **零格式变更** | 0 | **最小集采用**，避免 S1 被 `.qi` 格式阻塞 |
| B. 中期（S3，与 M1 合并） | `.qi` 增 trait 段（含「有默认体」标记与可选默认体）+ `impl Trait for Type` 记录（不限 `pub`）；消费方 typeck 把 `.qi` impl 进 impl 表；默认体从 `.qi`/依赖源码取 | M–L，牵动 `render.rs`/`interface.rs`/`typing.rs`/bridge | **推荐**（S3 一次做） |
| C. 长期 | 接口驱动解析：typeck 按 import graph 查接口方法表，bridge 降级为老 `.qi` 兼容层并删除 | XL | M1 的终局，M2 跟随 |

### 5.3 S3 的 `.qi` 实际形态（2026-12-07 落地，头仍为 v1）

```text
// qlang interface v1
// package: dep

// source: src/lib.ql
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Known {
    pub value: Int,
}

impl Named for Known {}

impl Named for Special {
    fn name(self) -> Int {
        return 9
    }
}
```

落地结论（对应原草图的三个约束）：①**默认体内嵌**，不再是「标记 + 依赖源码」，故消费方 bridge **不再读依赖源码**，全部从 `.qi` 取；②头**不 bump**，仍是 `// qlang interface v1`——新增的是 trait 方法体与 impl 记录两类可选段，`render.rs` 只在有默认体/有 trait impl 时才写，`interface.rs` 的严格解析对旧产物零变化（只加可选段不 bump 版本，避免 ql-lsp/ql-analysis 数百条金样字符串改动）；③旧 v1 产物 MUST 继续可读：缺失默认体/impl 记录时 bridge 不产出任何结论、行为回落到 M2-S1/S2（不报新错，兼容测试 `trait_default_method_bridge_ignores_a_legacy_interface_without_bodies` 锁定）。

### 5.4 bridge 触点清单

| 文件 | S3 要做什么 |
|---|---|
| `crates/ql-cli/src/trait_default_method_forwarders.rs` | 默认体复制规则扩展到库包构建（依赖侧无具体 impl 目标时不能失败，见 §5.6） |
| `crates/ql-cli/src/dependency_bridge_public_method_forwarders.rs` | trait impl 方法（含非 `pub`）的消费方可见性 |
| `crates/ql-cli/src/dependency_bridge_modules.rs` | `.qi` 里 impl/trait 段的 Module 组装 |
| `crates/ql-cli/src/dependency_generic_bridge/*` | 与 trait 无直接关系；M2 不碰文本特化路径 |

### 5.5 最小集下的跨包承诺（写清楚，防止误用）

S1/S2 承诺：单包内一切按 §2.4；跨包只保持**今天已验证可行**的形态（`ergonomics-mechanisms.md:103`）：依赖包声明 trait（无默认体或消费方不依赖默认体）、消费方在**本地类型**上 impl、消费方在**本地泛型函数**里按 bound 调用。S1/S2 MUST NOT 声称跨包 trait 已支持；跨包报错时 SHOULD 提示「trait 跨包分发尚未桥接（M2/S3）」，而不是让用户看 `unknown member` 猜。

### 5.6 默认方法互操作（最小集里最容易被忽略的一环）

单包内默认方法今天能直接调（`p05_default` exit 42），机制是 forwarder 把 trait 默认体**复制成 `extend Type { 同名方法 }`**。这改变了成员查找的命中位置：具体类型上的默认方法调用实际命中 **extend 方法**（§3.2 第 2 级），而不是 trait 默认方法（第 3 级）。于是 S1 要分两种情形：

1. **impl 重述了方法**（`p01` 形态）：bound 调用解析到 `MethodTarget{item_id: trait_item}` → MIR 换 `FunctionRef::ImplMethod` 即可。
2. **impl 未重述、用默认体**（`p17_bound_default`/`p34_default_via_bound` 形态）：bound 调用同样解析到 trait_item，但真正有函数体的是 forwarder 复制出的 extend 方法；S1/S2 必须把这个 target 解析到**那份副本**（按「trait 方法名 + 具体类型」找 forwarder 生成的 extend 项），否则仍然 `no body to lower`。

实现注意：forwarder 是 CLI 源重写（`trait_default_method_forwarders.rs:20`），在 MIR 之前执行，MIR/codegen 都能看到复制后的 `extend` 项——前提是派发查询按「方法名 + 目标类型」找 extend 项，而不是按 trait_item 找。

**S3 落地（2026-12-07，跨包）**：`.qi` 记录 trait 默认体后，消费方 `crates/ql-cli/src/dependency_bridge_trait_default_methods.rs` 在源重写阶段把依赖 trait 的默认体复制成 **`extend <具体类型>` 块**（与单包 forwarder 同一机制、同一优先级），并写 `impl <Trait> for <消费方类型> {}` 标记让 typeck 的 impl 完整性检查通过；impl 重述的方法体也从 `.qi` 原样复制，恒为直接调用、无 vtable/间接调用。`impl[T] Named for Pair[T]` 复制为泛型 `extend [T] Pair[T]`（bound 保留），后续与单包 S2 一样逐实例单态化。与 M1 导入方法表去重：桥在收集「依赖公开类型方法」时排除实现依赖 trait 的方法（`dependency_public_struct_method_bridge_candidates_excluding_traits`），避免同一 receiver 方法被 M1 表与 trait 副本各记一份；用户自己的 `extend`/impl 优先（桥只在消费方未定义同名方法时复制）。

**S1 落地（2026-12-07）**：`crates/ql-codegen-llvm/src/trait_dispatch.rs` 的 bound 解析正是这个顺序——先在实例化 receiver 类型上找 `impl` 的同名方法，找不到再在该 receiver 类型（`impl Trait for Type` 的 target）对应的 `extend` 块里按方法名找 forwarder 副本；`p17`/`p34`/`p35` 因此转绿。副本体里的 `self.name()` 等普通直接调用由 emitter 的解析后可达性闭包补齐。`p08` 当时是反例：`impl[T] Named for Pair[T]` 带 impl 泛型，CLI forwarder 直接跳过，没有副本可找，故按内部诊断拒绝；**S2 已把 forwarder 泛型化**（复制成 `extend [T] Pair[T]`，带 bound 时保留 bound），`p08` 转绿、残留金样删除，IR 断言扩展到 `tests/codegen/pass/trait_generic_impl_default_method.ll`（每个实例化接收者一份 `label` 定义，`label` 体内直调同名 `name` 副本）。`[IR]` 断言「默认方法体只出现一份」由 `tests/codegen/pass/trait_bound_default_dispatch.ll` 覆盖：`label` 只有 forwarder 副本一个 `define`，没有 trait 体的第二份实现。

## 6. 诊断设计

原则：**check 期能判的绝不留给 build**；build 期不出现内部术语（`has no body to lower`、`concrete impl/extend target type` 属内部错误，S1/S2 后 SHOULD 不再对用户出现）。

| 场景 | 现状（实测原文） | 目标 |
|---|---|---|
| impl 缺方法 | ``missing method `tag` in `impl Named for User` ``（`p02`） | 保持；建议追加 `note: trait `Named` 声明在 <行>` |
| impl 方法签名不符 | ``method `name` in `impl Named for User` has the wrong signature: trait declares `fn name(self) -> Int`, implementation declares ...``（`p03`） | 保持（已含双侧签名） |
| 重复 impl | ``conflicting implementations of `Named` for `User` ``（`p04`） | 保持 |
| 实参未实现 bound | ``type `Plain` does not implement `Named`, which the bound on `T` requires``（`p07`） | 保持；SHOULD 追加 `help: 实现 impl Named for Plain`（`ql-analysis/src/unknown_member_hints.rs` 已有同类提示通道） |
| 上界没有该方法 | ``unknown member `name` on type parameter `T`; its bound(s) `Marker` declare no such method``（`p33`） | 保持 |
| 上界方法歧义 | ``ambiguous method `m` on type `S`; multiple matching methods found``（`p11`） | 保持；歧义时 SHOULD 列出候选 trait |
| bound 方法 build 失败 | ``function `name` has no body to lower`` / ``only supports receiver methods with a concrete impl/extend target type``（`p06`/`p08`/`p42`） | **S1 已修掉**（`p06/p16/p19/p32/p37/p42` 转绿，`p17/p34/p35` 默认方法经 bound 亦转绿）；「泛型 `impl` 未重述的默认方法」一类（`p08`）在 S2 后也不再落这条内部错误（forwarder 泛型化后按实例生成副本，`p08` 转绿，残留金样删除）；仍可能出现的是泛型 impl 自身方法在 receiver/签名涉及 `T` 时的单态化限制（内部诊断，属单态化分片，不在 M2 诊断整理范围） |
| `impl Trait for 内置类型` | ``unknown member `text` on type `Int` ``（`p39`/`p43`/`p44`） | S3 前：check 期 SHOULD 报「内置类型暂不支持 impl，M2/S3 之后可用」，而不是 `unknown member` |
| 跨包 trait 方法 | ``unknown member `name` on type `Known` ``（`app7`/`app8`） | S3 前：SHOULD 追加「trait impl 跨包尚未桥接」note（见 §5.5） |
| `Self` | ``unresolved type `Self` ``（`p28`/`p36`） | 不做（§9）；语法上 SHOULD 继续报错，不要半支持 |
| supertrait | ``expected `{` after trait name``（`p31`） | 不做；错误信息可加 ``note: supertrait 不在本版本，改用多个上界 [T: A + B]`` |
| 关联类型 | `p21` 形态的 `expected expression`（解析层） | 不做；不提供语法糖，避免误导 |

诊断归属：parser 级（`Self`/supertrait/关联类型）在 `crates/ql-parser`；语义级（impl 完整性、bound、成员）在 `crates/ql-typeck`（`trait_impls.rs` 与 `typing.rs:4255`/`:4537`）；跨包提示走 `ql-analysis`。每条新诊断建议配 `tests/ui/*.ql + .stderr` 金样。

## 7. 分片实施计划

| 分片 | 语义 | 触点 | LOC 估 | 依赖 |
|---|---|---|---|---|
| **S1** | 单包泛型 bound 方法派发：bound 调用在实例化后直接调 `impl` 方法 | **实际落地（2026-12-07）**：`ql-codegen-llvm` 新增 `trait_dispatch.rs`（按实例化 receiver 类型 + 方法名在 HIR 解析 `impl`/`extend` 方法）；`emitter/mod.rs` 建签名前把 `FunctionRef::TraitMethod` 改写到具体方法、并对解析出的方法补可达性闭包；`renderer/mod.rs` 调用点共用同一张解析表。**MIR 不改**（每模块只 lower 一份泛型体，receiver 仍是 `Ty::Generic`，lowering 里无法定型） | ql-codegen-llvm +260、ql-cli tests +120、fixtures/goldens +2 | 无 |
| **S2** | 默认方法互操作（bound + 默认体 → forwarder 副本）+ 泛型 impl 的默认方法副本 | **实际落地（2026-12-07）**：默认方法经 bound 已随 S1 转绿（`trait_dispatch.rs` 先找 impl 同名方法，找不到再在 target 的 `extend` 块按方法名找 forwarder 副本；`p17`/`p34`/`p35` 绿）；S2 把 CLI forwarder 泛型化——`impl[T] Trait for Pair[T]` 未重述的默认方法复制成 `extend [T] Pair[T]`（保留 bound），逐实例单态化成副本，`p08` 转绿、残留诊断金样删除 | ql-cli `trait_default_method_forwarders.rs` +90、tests +150 | S1 |
| **S3** | 跨包 `.qi` trait/impl 记录 + 消费方 bridge 复制定制 | **实际落地（2026-12-07，trait 部分；内置类型 impl 仍在后续分片）**：`ql-project/src/render.rs` 把 trait 默认体与 trait impl（`{}` 或重述体）写进 `.qi`（v1 头不变）；`ql-cli` 新增 `dependency_bridge_trait_default_methods.rs`，从 `.qi` 复制默认体成 `extend`/`impl` 标记并加入源重写；`dependency_public_types.rs` 增加排除 trait 方法的候选收集，避免与 M1 方法表重复 | `render.rs` +60、新 bridge 模块 ~700、`dependency_public_types.rs` +40、tests +330 | S2 + M1 接口方法表 |

每片的验收矩阵：

**S1**（✅ 已交付，2026-12-07）
- `[UI]`：impl 完整性四例（`p02`/`p03`/`p04`/`p11`）文案不变；`p33` 上界无方法文案不变（本次未改 typeck，零漂移）。
- `[IR]`：`tests/codegen/pass/trait_bound_static_dispatch.ll`（泛型函数实例化后直调 impl 方法，无间接调用、无 `TraitMethod` 残骸，231 行）+ `trait_bound_default_dispatch.ll`（默认方法经 bound → forwarder 副本）。新增 `crates/ql-cli/tests/codegen_trait_bound_dispatch_ir.rs` 注册（关掉 `QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION`，锁后端自己的单态化）。
- `[EXE]`：`ramdon_tests/executable_examples/122_sync_trait_bound_static_dispatch.ql`、`123_sync_trait_bound_default_dispatch.ql`（均 exit 42，已登记 `crates/ql-cli/tests/executable_examples.rs` 与 README）。
- `[S1]`：`p06`/`p16`/`p19`/`p32`/`p37`/`p42` 的 run 全部转成功（exit 6/6/3/9/5/21），`p17`/`p34`/`p35` 默认方法形态亦转绿（exit 7/9/9）；`p01`/`p05`/`p30` 与其余历史探针输出逐字节不变（42 探针 diff 后仅 S1/S2 相关 9 个变化）。
- 风险与缓解（落地后回填）：①多上界同名方法 → 保持歧义报错（`bound_method_target` 未改，codegen 只处理已定型 receiver；解析按定义顺序取首个匹配，依赖 check 期已拒重复 impl）；②实例化 receiver 未知 → 维持 check 期错误，不进 codegen（`ImplInstantiation.receiver_ty` 为 `None` 时直接复用既有诊断）；③`receiver_ty` 语义 → 用 `mono.rs` 的 `ImplInstantiation.receiver_ty` 唯一定义；④解析出的 forwarder 副本带体 → 解析后补 `collect_reachable_functions`，否则渲染报 `could not pick an instantiation for this direct call`（实现中已踩到并修掉）。

**S2**（✅ 已交付，2026-12-07）
- `[IR]`：✅ 默认方法体只发一份（`tests/codegen/pass/trait_bound_default_dispatch.ll`：`label` 只有 forwarder 副本一个 `define`）+ bound 默认调用直调该副本；泛型 impl 的默认方法按实例各发一份（`tests/codegen/pass/trait_generic_impl_default_method.ll`：`..._label__inst_Int` / `..._label__inst_Bool` 各一个 `define`，`label` 体内直调同名 `name` 副本；关 `QLANG_LEGACY_LOCAL_GENERIC_SPECIALIZATION` 锁后端自己的单态化）。注册在 `crates/ql-cli/tests/codegen_trait_generic_impl_default_method_ir.rs`。
- `[EXE]`：`p17`/`p34`/`p35` ✅ S1 转成功；`p08` ✅ S2 转成功（build ok / run exit 2）；新增 `ramdon_tests/executable_examples/124_sync_trait_generic_impl_default_dispatch.ql`（具体直调 + bound 调用 + 默认方法链 `twice → label → name`，exit 42）；`p05` 不回归 ✅。
- `[UI]`：默认方法未实现/签名不符文案与 S1 一致（未改 typeck）。
- 风险与缓解（落地后回填）：①forwarder 只复制「target 泛型实参恰好等于 impl 泛型参数、顺序一致」的形态，`impl[T] Trait for Box[Pair[T]]` 等组合不复制、保留既有清晰诊断（单测 `a_generic_impl_over_a_non_type_parameter_target_gets_no_forwarder` 锁定）；②bound 保留在 `extend` 头上（`extend [T: Named] Pair[T]`），extend 侧 bound 检查保持原语义；③默认方法体里的 `self.other_default()` 链在副本内直调（124 例覆盖两层），深层递归与跨包组合仍留 S3；④依赖包默认方法仍失败 → 明确报「M2/S3」，不在 S2 承诺。

**S3**（trait 部分 ✅ 已交付，2026-12-07；内置类型 impl 未做）
- `[CROSS]`：✅ dep 声明 trait（带默认方法与默认方法互调）+ consumer 直接调用 / 泛型 bound 调用 / consumer 本地类型 impl / `impl[T] Trait for Pair[T]` 泛型 impl 默认方法；`.qi` v1 旧产物只读兼容（`trait_default_method_bridge_ignores_a_legacy_interface_without_bodies`）。6 条 project 级探针见 `crates/ql-cli/tests/project_run_dependency_trait_default_methods.rs`（dep+consumer 真编译运行，exit 7/7/7/9/7/42）。
- `[EXE]`：`ramdon_tests/executable_examples/132_cross_package_trait_default_method`（exit 42，已登记 `crates/ql-cli/tests/executable_examples.rs`）。`impl Display for Int/String/Bool` + `print[T: Display]` 仍待后续分片。
- `[UI]`：未改 typeck，跨包 trait 缺 impl/签名不符沿用单包同文案（零漂移）。
- `[IR]`：跨包走的是源重写后的人手源，副本体内全是直接调用（单测断言渲染结果不含 `dyn `/`vtable`）；单文件 IR 金样由 S2 的 `trait_generic_impl_default_method.ll` 继续锁定。
- 风险与缓解（落地回填）：①`.qi` 兼容 → 采用「只加可选段、头不 bump」，旧产物回落到 M2-S1/S2 行为且不报新错（单测锁定）；②与 M1 重叠 → 桥排除实现依赖 trait 的方法、复制的 `extend` 只在消费方无同名方法时写入，故 M1 方法表与 trait 副本不双记；③bridge 双跑 → 现有跨包 golden 未出现条数变化（`ql check --sync-interfaces` 回归）。

## 8. 机制落地后 stdlib 怎么用（2–3 个示例）

### 8.1 `Display`：一个打印入口替代八个 `print_*`

现状：`std.out` 按类型分名字（`print_int`/`print_bool`/`print_hex`…，`standard-library.md:693-696`），根因是同名 `print` 跨包桥按符号名生成 forwarder 会链接期重定义（`:696`）。trait 静态派发 + 单态化天然解决：泛型入口只有一个符号，实例化按 `T` 去重。

```ql
// std.out（S3 之后）
pub trait Display {
    fn render(self) -> String
}

pub fn print[T: Display](value: T) -> Option[Int] {
    return write_line(value.render())   // 内部仍走现有 write_line
}

// 使用：先 impl 再 print，不需要选择 print 的变体
impl Display for User {
    fn render(self) -> String { return format_int(self.id) }
}
```

依赖标注：`print[T: Display]` 的跨包可见性与 `impl Display for Int`（内置类型）都依赖 **S3**；单包内 `print[T: Display]` + 用户类型 impl 在 **S1/S2** 即可用（`p34` 形态）。

### 8.2 `Error`：统一错误枚举的契约

现状：`IoError`/`FsError`/`ParseError`/`MapError`/`CapacityError` 各自手写 `code()`（`standard-library.md:483`；`ergonomics-mechanisms.md:96`），`std.result` 的 `map_ok` 把错误固定成 `Int`（`stdlib/packages/result/src/lib.ql:55`）。

```ql
// std.core（目标形态）
pub trait Error {
    fn message(self) -> String
    fn code(self) -> Int
}

// 各包：
impl Error for IoError {
    fn message(self) -> String { return "io: " + io_error_name(self) }  // 示意
    fn code(self) -> Int { return io_code(self) }
}
```

依赖标注：**本轮只给契约**。`Result[T, E: Error]` 的泛型化与 `?` 的错误转换要等 `?` 解糖（§4.3，M2b 之后），不在 S1–S3；但单包内「trait 方法返回具体 `Result` 再用 `?`」现在就能写，不受影响。

### 8.3 `Iterator`：`for` 的接口（M2b，明确不在本 RFC 实施）

```ql
pub trait Iterator[T] {
    fn next(var self) -> Option[T]
}
// for v in vec → 由 M2b 解糖为 next() 循环；现有数组/元组/String 的 for 保留为内建 fallback
```

依赖标注：`for` 现在只接数组/元组/`String`（`typing.rs:6833`/`:6878`，apidoc 复核），改成 trait 查询是**大语义改动**（`ergonomics-mechanisms.md:136` 风险已列），本 RFC 只保证「trait 的机制形状能承载它」：`trait Iterator[T]` 用 trait 泛型参数替代关联类型（§9 的理由），`next(var self)` 用现有 receiver kind。

## 9. 不做清单与理由

| 不做项 | 理由 | 何时可重开 |
|---|---|---|
| `dyn Trait` / object-safe / 动态分发 | typeck 无 `dyn` 与 object-safe 概念（`type-system.md:86`）；需要 vtable/胖指针/ABI 新符号，破坏 no_std 可预测性；stdlib 现状用不到 | 有真实「异构集合」需求且 ABI 有预算时 |
| 关联类型（`type Item`） | typeck 无 projection 机制；v1 用 trait 泛型参数 `trait Iterator[T]` 平替 | M2b 真做 Iterator 时再评估 |
| supertrait（`trait A: B`） | parser 不支持（`p31`）；多上界 `[T: A + B]` 已覆盖 90% 用法 | 多上界组合爆炸时 |
| `Self` 返回 / `Self` 参数 | `unresolved type Self`（`p28`/`p36`）；impl 完整性按签名文本比对，引入 `Self` 需要类型代入 | 关联类型/派生一起做时 |
| `impl Trait for 内置类型` | `implements_trait` 只认 `Ty::Item`（`typing.rs:4167`），非名义类型只走 extend（`:4537`）；列为 **S3 必须项**而非永久不做 | S3（`Display` 前提） |
| 泛型 `impl on 泛型类型` | `monomorphization.md:96` 已拒；属单态化分片，M2 不越权 | 单态化方法级泛型落地后 |
| 跨包 trait（本 RFC） | `.qi` 需格式决策 + 与 M1 接口方法表同批触点；强行塞进 S1 会拖垮最小集 | S3 |
| 方法重载 / trait 默认方法级泛型 / 自动派生 | 方法侧重载今天不支持（`standard-library.md:398`）；派生会引入反射式代码生成，收益低于成本 | 单独机制评估 |
| orphan rule | 单包内无意义；跨包时与 M1 的导入规则一起定 | S3/M1 一起 |
| 运算符/索引协议（`+`/`==`/`[]`） | 属 M4（`ergonomics-mechanisms.md` §4），与 trait 机制解耦 | M4 独立推进 |
| `Drop` 的 trait 化扩展 | `Drop` 已是编译器已知 trait 名（`render.rs:273`/`:287`、`drop_impl.rs`），M6 有独立分片 | M6 |

## 10. 给 lead 的 3 步实施建议

1. **先做 S1（单包泛型静态派发，3–4 人日）**。依赖：无（typeck 解析/校验已就绪）。验收：§2.4 的八条历史探针全部转绿 + 新 IR 金样（直接调用、无间接）+ 现有 trait 测试零回归；`p01`/`p05`/`p30` 不回归。完成后 M2 的「机制可用」成立，stdlib 可以开始用「`[T: Trait]` + 用户 impl」重构**单包内**的抽象。
2. **再做 S2（默认方法互操作，2–3 人日）**（✅ 已交付 2026-12-07）。依赖 S1。验收：`p17`/`p08`/`p34`/`p35` 转绿；`.ll` 里默认方法体只出现一次；依赖包默认方法失败时给出「M2/S3」明确提示而不是内部错误。完成后「impl 不重述即继承」的单包语义完整。
3. **最后做 S3（跨包 `.qi` + 内置类型 impl，与 M1 合并排期）**。依赖 S2 + M1 的接口方法表（同改 `typing.rs:4537`/`:4665`，避免两次动同一函数）。验收：跨包 fixture（dep trait + consumer impl + consumer 泛型调用）、`impl Display for Int`、`.qi` v1 只读兼容、bridge 现有 golden 双跑通过。完成后 stdlib 的 `Display`/`Error` 才有落地前提。

如果只想先拿最小收益：S1 单独就能消除「`ql check` 过、`ql build` 炸」这个最伤用户的缺口；S2/S3 是让默认方法与 stdlib 兑现。

## 11. 开放问题

1. `.qi` 默认方法体：内嵌源码 vs 只记「有默认体」+ 依赖源码取——需 spike（`ergonomics-mechanisms.md:139` 的风险）。
2. `impl Trait for 泛型实例化`（`impl Named for Pair[Int]`）今天可跑（`monomorphization.md:97`），但 bound 下未验证；S1 的实现要顺带覆盖还是显式拒绝，需要一条探针定。
3. 多上界同名方法的歧义规则：现状 `bound_method_target` 返回 `None` 后落到 `unknown member`；是否改成 `ambiguous method` 专用诊断（与 `p11` 对齐）。
4. 默认方法体里再调用同 trait 的其它方法（递归/自引用）：S2 只验收一层，深层递归与跨包组合留给 S3。
5. 与 M1 排期的重叠：`typing.rs` 的 `select_member_target`（`:4537`）与 `select_method_target`（`:4665`）是 M1 与 M2/S3 的公共触点，谁先改、如何避免两次改同一段，需要 lead 协调。
6. `[T: Trait]` 的方法值（`let f = value.method`）与 LSP completion（`ql-lsp` 用 `.qi`）不在本轮，但会影响后续 `variant` 设计。
7. M2b（`Iterator` + `for` 解糖）与 ownership/borrowck 的交互：`for` 的 iterable 生命周期与 `next(var self)` 的借用规则。

## 附录 A 探针矩阵（2026-12-07 实测，探针目录 `target/m2/probes/`）

| 探针 | 场景 | check | run | 结论 |
|---|---|---|---|---|
| `p01_basic` | trait + impl + 具体调用 | ok | exit 7 | ✅ 基线可用 |
| `p02_missing` | impl 缺方法 | FAIL `missing method` | — | ✅ 诊断 |
| `p03_sig` | impl 方法签名不符 | FAIL `wrong signature` | — | ✅ 诊断 |
| `p04_dup` | 同类型重复 impl | FAIL `conflicting implementations` | — | ✅ 诊断 |
| `p05_default` | 默认方法 + 空 impl | ok | exit 42 | ✅ 默认方法可用（forwarder） |
| `p06_bound` | `[T: Named]` 调方法 | ok | FAIL `has no body to lower` | ❌ **S1 缺口** |
| `p07_bound_unsat` | 实参未实现 bound | FAIL `does not implement` | — | ✅ 诊断 |
| `p08_generic_default` | 泛型 impl + 默认方法 | ok | exit 2 | ✅ S2 已交付（forwarder 泛型化） |
| `p11_ambiguity` | impl/extend 同名歧义 | FAIL `ambiguous method` | — | ✅ 诊断 |
| `p16_where_bound` | `where T: Named` | ok | FAIL `has no body to lower` | ❌ **S1 缺口** |
| `p17_bound_default` | bound + 默认方法（另一形态） | ok | FAIL `only supports…` | ❌ **S2 缺口** |
| `p18b_extend_vs_impl` | impl 与 extend 同名 | ok | exit 10 | ✅ impl 优先（待固化规则） |
| `p19_multi_bound` | 多上界调用 | ok | FAIL `has no body to lower` | ❌ **S1 缺口** |
| `p21_enum_impl` | enum 变体构造写法（`Kind.A`） | FAIL `expected expression` | — | 语法边界 |
| `p22_assoc_fn` | trait 关联函数（无 receiver） | ok | exit 3 | ✅ 关联函数可用 |
| `p26_generic_impl_own_method` | 泛型 impl 自有方法 | ok | exit 1 | ✅（无 trait） |
| `p28_self` | `-> Self` | FAIL `unresolved type Self` | — | ❌ 不做 |
| `p30_enum_impl` | enum impl trait + 直接调用 | ok | exit 1 无诊断 | ✅ |
| `p31_super` | supertrait 语法 | FAIL `expected {` | — | ❌ 不做 |
| `p32_transitive` | 传递 bound 调用 | ok | FAIL `has no body to lower` | ❌ **S1 缺口** |
| `p33_bound_chain` | 上界无该方法 | FAIL `unknown member … bound(s) …` | — | ✅ 诊断 |
| `p34_default_via_bound` | bound 调默认方法 | ok | FAIL `only supports…`（span=trait 声明） | ❌ **S2 缺口** |
| `p35_where_bound` | `where` + 默认方法 | ok | FAIL `has no body` + `only supports` | ❌ **S2 缺口** |
| `p36_self_return` | `-> Self` + impl 返回具体类型 | FAIL `unresolved Self` + 签名不符 | — | ❌ 不做 |
| `p37_multi_bound` | `[T: A + B]` | ok | FAIL 两个方法各报 | ❌ **S1 缺口** |
| `p39_impl_builtin` | `impl Named for Int` | FAIL `does not implement` + `unknown member` | — | ❌ S3 |
| `p40_impl_concrete_generic` | `Pair[Int] { .. }` 字面量 | FAIL `expected ;` | — | 语法边界（与 trait 无关） |
| `p42_multi_arg` | trait 方法带第二参数 | ok | FAIL `has no body` + `only supports` | ❌ **S1 缺口** |
| `p43_builtin_direct` | `41.text()` | FAIL `unknown member` | — | ❌ S3 |
| `p44_string_impl` | `"hi".text()` | FAIL `unknown member` | — | ❌ S3 |

## 附录 B 证据索引（本文引用的关键 file:line）

| 文件:行 | 事实 |
|---|---|
| `crates/ql-parser/src/parser/item.rs:280`/`:316` | `parse_trait`/`parse_impl` 已存在 |
| `crates/ql-ast/src/items.rs:203-209`/`:213` | `TraitDecl`/`ImplBlock` AST |
| `crates/ql-typeck/src/typing.rs:204` | `current_generic_bounds` |
| `crates/ql-typeck/src/typing.rs:1027` | `generic_bounds_for_function`（`[T: …]` 与 `where` 合流） |
| `crates/ql-typeck/src/typing.rs:1085` | `bound_method_target`（上界方法定位，2 命中→歧义） |
| `crates/ql-typeck/src/typing.rs:4028`/`:4139`/`:4167` | bound 调用点检查 / `implements_trait` / `ty_item_id`（只认 `Ty::Item`） |
| `crates/ql-typeck/src/typing.rs:4255` | `check_member` 泛型分支 |
| `crates/ql-typeck/src/typing.rs:4537`/`:4606`/`:4665` | 成员/方法/默认方法解析（优先级实现处） |
| `crates/ql-typeck/src/trait_impls.rs:47`/`:180`/`:306`/`:326` | impl 完整性/签名/重叠检查 |
| `crates/ql-hir/src/node.rs:9-15` | `FunctionRef::TraitMethod{…}` |
| `crates/ql-mir/src/operand.rs:65-110` | `Rvalue::Call{type_arguments,…}`（逐调用点类型实参） |
| `crates/ql-mir/src/lower.rs:847`/`:2937`/`:3560` | `method_function_ref`（Trait→TraitMethod）/ `lower_call_components` / `receiver_ty()`（TraitMethod→None） |
| `crates/ql-mir/src/lower.rs:2471` | `lower_question`（`?` 走具体 enum，不查 trait） |
| `crates/ql-codegen-llvm/src/mono.rs:22-52`/`:220`/`:382` | `ImplInstantiation` / `symbolic_calls` / `function_instantiations` |
| `crates/ql-codegen-llvm/src/emitter/mod.rs:1346`/`:1423`/`:1452`/`:6639` | `build_signature` / `no body to lower` / `only supports receiver…` / `method_function_ref` |
| `crates/ql-codegen-llvm/src/naming.rs:697` | `library_function_refs` |
| `crates/ql-project/src/render.rs:80-82`/`:203-217`/`:218-288` | `.qi` trait 签名（无默认体）/ impl 只记 pub |
| `crates/ql-project/src/interface.rs:84`/`:183` | `.qi` 读取入口 |
| `crates/ql-cli/src/trait_default_method_forwarders.rs:20`/`:89`/`:133`/`:145`/`:164` | 默认方法复制成 `extend`；泛型 impl 复制成泛型 `extend [T] Pair[T]` |
| `crates/ql-cli/src/dependency_bridge_public_method_forwarders.rs:26`/`:65` | 跨包方法 forwarder 收集 |
| `docs/design/type-system.md:84-88` | 「只有静态分发」「跨包 trait 未桥接」现状结论 |
| `docs/design/syntax.md:365-391` | trait 表层语法与 forwarder 说明 |
| `docs/design/monomorphization.md:96-99`/`:211` | 泛型 impl/Drop 现状 / 文本特化只自由函数 |
| `docs/design/standard-library.md:693-696` | `print_*` 分名字的跨包桥根因 |
| `docs/design/platforms.md:90`/`:123` | 裸机链路与 ABI v1.3 |
