# M6 析构机制：泛型 Drop、枚举析构 glue、跨包析构链

**状态**：设计草案（结论已实测，未实现）
**基线**：`f6ad76b6`（2026-12-07，main tip；前置 G7「重赋值析构旧值」已落地）
**证据**：`target/m6design/probes/` 62 个探针（single 44 + 跨包 project 11 + adhoc 7），矩阵 `target/m6design/results2/matrix.json`；本机 Windows + 二进制 `ql`（2026-12-07 02:31 构建，含 G7）
**关联**：[destructors.md](./destructors.md)（已冻结的语义契约）、[ergonomics-mechanisms.md](./ergonomics-mechanisms.md) §六（M6 原始计划）、[ownership.md](./ownership.md)、[monomorphization.md](./monomorphization.md)、[trait-mechanism.md](./trait-mechanism.md)（M2）

## 〇、结论（给排期的人先看）

1. **不是从零**。非泛型单包 `impl Drop`、字段/数组/元组 drop glue、`move self`、per-local drop flag、条件析构、`defer` 与析构的顺序、`.qi` 里的 Drop 声明、依赖包 Drop 转发都已落地（§一）。M6 是在这套地基上补三类缺口，并修三个已实测的安全 bug。
2. **最小集 M6a**（单包泛型 Drop + 枚举 glue + P0/P1 修复）：**11–15 人日**（单人 2–3 周）。验收 = 4 个 IR golden + 16 个 run 探针 + 3 个「必须报错」探针。
3. **M6b 跨包**（`.qi` 所有权事实 + 泛化桥）：**8–11 人日**；必须等 **M1** 的 `.qi` 方法表定型，否则 `.qi` 再改一轮。
4. **M6c 硬化/迁移**（per-field drop flag、临时值、panic unwind、stdlib 容器迁移）：**10–15 人日**；必须等 **ownership P2（String 所有权切换）**，顺序反了会反复改 stdlib。
5. **Top 风险**：① 析构函数体搬字段 → 双重释放（探针 38 今天 `run=101`，P0，M6a 必须先堵）；② 枚举 glue 与现有 match/payload lowering 重复实现，tag/offset 一错就是静默错；③ 泛型 Drop 的实例集合依赖 `known_types` 完备性，跨包/未直接使用的实例会漏收（表现为「有析构的类型没析构」）。详见 §九。

## 一、现状：实测能力与缺口

测试口径：`ql check` / `ql run` 退出码。`run` 的返回码就是 `main` 的返回值（探针用「每次析构把 `log = log*100 + stamp`」编码析构顺序与次数，因此返回值可直接读出析构序列）。

### 1.1 今天已经能跑（正确语义，M6 不得回归）

| 探针 | 语义 | 今日结果 | 支撑实现 |
| --- | --- | --- | --- |
| 01 scope_order | 嵌套 scope + defer + 逆序析构 | 70201 | `defer` 先于 drop（07=701） |
| 02 field_drop | 单字段析构一次 | 1 | `render_drop_glue`/`render_field_drops` |
| 03 array_drop | 数组元素按索引正序析构 | 10203 | `Ty::Array` 分支 |
| 04 move_self_once | `move self` 只析构一次 | 1 | drop flag 清位 |
| 05 return_local | 返回移动后不再析构 | 1 | `emit_drop_flag_clear` |
| 06 reassign_old | `x = 新值` 先析构旧值 | **102**（G7 修复后） | `lower.rs:2131/2290` 重赋值旗标 |
| 07 defer_before_drop | defer 先执行、drop 后执行 | 701 | `RegisterCleanup` 顺序 |
| 09 nested_block | 内层先析构 | 201 | 作用域清理栈 |
| 12 concrete_inst_drop | `impl Drop for Holder[Int]` 只对 Int 实例生效 | 1 | `DropKey=(ItemId, args)` |
| 13/14 generic field | 声明级 owning 传播 | 1 | `owning_items` |
| 15/16/17 | 泛型函数的 T 参数/返回/局部，在单态化后正确析构 | 1 | mono 重 lower + `__ql_bridge_local_*` |
| 20 two_concrete_inst | 同一 item 的两个具体实例各析构一次 | 201 | `SignatureTable::destructor_for` 严格匹配 |
| 32 move_into_field | 值搬进字段后由字段负责析构 | 1 | owning 传播 |
| 33/34 early_return/loop_break | 早退出/break 路径析构 | 1 | 清理块 |
| 37 empty_destructor_field | 空析构体 + 字段仍有 glue | 1 | 析构先、字段后 |
| 39 field_order | 字段按声明顺序析构 | 102 | `struct_field_lowerings` 顺序 |
| 47 struct_own_drop_binding | 有 own Drop 的结构整值绑定 | 1 | — |

### 1.2 明确诊断（拒绝，符合当前规则，M6 只改其中两条）

| 探针 | 诊断原文（摘要） | 今日 | M6 后 |
| --- | --- | --- | --- |
| 10/51 泛型 Drop | ``generic `Drop` implementations are not supported yet: `impl[T] Drop for ...` has no monomorphized destructor`` | check=1 | **接受**（M6a） |
| 22/23 枚举 payload 搬出 | `cannot move a payload out of an enum value because the payload is a value of type 'Leaf', which has a destructor` | check=1 | **保留**（M6a），M6c 再评估 |
| 30c 枚举整值绑定 | 同上（**误报**：绑定的就是整个枚举值） | check=1 | **修复**（M6a） |
| 40 `impl Drop for String` | `String owns its memory in the caller: free it with free_string ...` | check=1 | 保留到 P2 |
| 41 Drop 当类型 | ``Drop` is a trait, not a type`` | check=1 | 保留 |
| 42 显式调用析构 | ``the destructor `drop` cannot be called`` | check=1 | 保留 |
| 43/46 重复 impl | `already has a Drop implementation` | check=1 | 保留（key 扩展到 (item,args)） |
| 31/44/45 | 探针自身叠加了额外错误（31 是笔误 `burn`，44/45 文件里先有重复 impl），不作为规则证据 | check=1 | — |

### 1.3 静默错（被接受但语义错误——M6 的核心清单）

按严重度排序：

| # | 探针 | 现象 | 根因（file:line） | 目标 |
| --- | --- | --- | --- | --- |
| P0 | 38 destructor_takes_field | `impl Drop for Bundle` 体内 `let owned = self.leaf`，`run=101`：**payload 被析构两次** | destructor 体内搬字段被 G17 放行；codegen 的字段 glue 不知道字段已被搬走（`render_field_drops` 无条件析构） | M6a：禁止析构体搬字段（诊断），或 per-field flag（M6c） |
| P1 | 30c enum_own_drop_binding | 有 `impl Drop` 的枚举做整值绑定被误判成 payload 搬出 | `analyze.rs:1166-1206`；`droppable_pattern_binding_ty` (`:1210`) 只看绑定类型 needs_drop，未区分「绑定 == 枚举本身」 | M6a：`payload_ty == pattern_ty` 时放行 |
| P1 | g7b_field_assign | `slot.leaf = Leaf{2}` 旧值不析构，`run=2`（应 102） | G7 只覆盖 per-local place（`lower.rs:2131/2290`），字段 place 的重赋值没有旧值析构 | M6a：字段/元素 place 重赋值 = 无条件析构旧值 |
| P1 | g7b_array_assign | `leaves[0] = Leaf{3}` 旧元素泄漏，`run=302`（应 10203） | 同上；数组元素按索引正序析构（03 口径） | 同上 |
| P1 | 21/24/25/26/27 | 枚举 payload 一次都不析构（`run=0`），值内副本泄漏 | typeck 不把枚举算 owning；codegen `render_field_drops` 遇 `Ty::Item` 静默 return；`check_drop_type_signatures` 不递归 enum | M6a：枚举 glue（§四） |
| P1 | 18 generic_method_t | 泛型 impl 方法体内 `let owned: T = self.value` 从不析构（`run=0`） | 单态化对 impl 方法体不登记局部析构（free 函数路径会登记，见 15/17） | M6a：impl 方法体在 mono 时按 substitutions 登记局部 drop |
| P2 | 50/55/57 跨包 | 依赖返回的 Drop 值/带 payload 的枚举，消费方不析构（`run=0`） | 转发只在「消费方源码 import 了该类型名」时生成（`dependency_bridge_drop_forwarders.rs:305-317`）；推断出的 `Ty::Import` 不满足 needs_drop | M6b |
| P2 | 52/53/53b 跨包 | 参数化 `impl Drop for Slot[Int]`、字段 owning 不跨包（`run=0`） | `.qi` 只记录具体 Drop impl，不记录「字段有析构」这一所有权事实 | M6b |
| P2 | 54 跨包泛型函数 | `ql run` 报 `cannot synthesize direct dependency public function bridge for generic function 'new_slot' yet` | 泛型函数的直接依赖桥未实现（不是析构 bug，是 M6b 的前置） | M6b |
| P3 | 08 temp_leak | 临时值不析构（`run=0`）：表达式语句、`let _`、语句位置 `if` 的丢弃值全部泄漏 | 丢弃点没有 cleanup 认识这些值（`lower_expr_statement` 只发 `Eval`） | **M6b1 已做（2026-12-07）**：三种丢弃形状在丢弃点就地析构一次，`135/136/137` 实测 exit 10/11/7（基线 0）；`for` 与返回位置不在本切片（见 §3.7、M6b-2/M6c） |
| P3 | 35 panic | panic → trap（`run=0xC000001D`），无 unwind 析构 | 文档已定的非目标 | M6c 评估 |

### 1.4 「30b 接受、但不析构」这一格很重要

`impl Drop for Maybe { fn drop(move self) }` 在**类型检查层已接受**（30b `check=0`），但枚举不可析构，所以该 impl 永不运行（30b `run=0`）。这说明**枚举 own Drop 的 typeck 部分已经通了，缺的只是 owning 判定与 codegen glue**——这也是 M6a 里最便宜的一块。

## 二、缺口精确定位

### 2.1 泛型 Drop 被拒（`crates/ql-typeck/src/drop_impl.rs`）

- 拒绝点：`drop_impl.rs:360-371`（`if !impl_block.generics.is_empty()` → error，:369 原文见 §1.2）；泛型参数作为 target 另有一条 `:433-436`。
- 已具备的键设计：`DropKey = (ItemId, Vec<Ty>)`（`:45-52`），`insert(item_id, args, target)`（`:62`）与 `method(ty)`（`:140-145`）都按类型实参精确匹配；`destructor_args` 取 `Ty::Item{args}`（`:38-43`）。
- 已具备的 owning 判定：`collect_owning_items`（`:68-96`）从 struct 字段做不动点传播；`needs_drop`（`:120-130`）回答 `owning_items ∨ targets[(item,args)]`。
- 结论：**泛型 Drop 不是「没有数据结构」，而是缺三件事**：① typeck 不再拒绝，改为按已知实参展开；② 枚举分支进 owning（§2.2）；③ 单态化/代码生成把每个实例的析构函数真正 lower 出来（地基在 `mono.rs` 与 `layout.rs`，见 §2.3）。

### 2.2 枚举无析构 glue

三处独立缺口，缺一不可：

1. **typeck owning**：`collect_owning_items`（`drop_impl.rs:68-96`）只遍历 `ItemKind::Struct` 的字段；`ItemKind::Enum` 的 variant payload 从不参与 → `needs_drop(Maybe[Leaf]) = false`，MIR 不给这个局部登记清理。
2. **codegen 静默跳过**：`renderer/mod.rs:576-633` 的 `render_field_drops` 对 `Ty::Item { .. } => {}`，随后 `let Ok(fields) = struct_field_lowerings(...) else { return; }`（:616-622）——枚举在这里**静默 return**，没有诊断。`check_drop_type_signatures`（`emitter/mod.rs:834-863`）的 `Ty::Item` 分支写死 `ItemKind::Struct`（其余 `return`），也不递归枚举 payload。
3. **MIR 有意不做**：`lower.rs:3068-3078` 注释写明「枚举不被析构……payload 留在来源局部，让恰好一次析构落在它身上；变体再持有一份永不析构的副本。这是 enum drop glue 出现前的内存安全折中」。实测（21 的 IR）连那一次都没有：payload 局部没有 drop flag，`run=0` —— 实际语义是**纯泄漏**（对 P2 之前的 `*mut` 句柄安全；对将来 `String`/`Box` 是漏洞，必须靠 M6a 补）。

### 2.3 单态化/代码生成已为泛型析构预留

- `crates/ql-codegen-llvm/src/mono.rs:1-9` 文档头：泛型 impl/extend 的方法「按目标类型的每个实例各 lower 一份，带该实例的 substitutions」；`ImplInstantiation`（`:19-42`）带 `substitutions`、`lengths`；`struct_instantiations`（`:56-73`）从 `typeck.known_types()` 收集；`block_instantiations`（`:79`+）按 `Ty::Item{args}` 展开 impl 块。
- `layout.rs:74-100` 的 `destructor_for(function, ty)` 文档已明确写「`receiver_ty` 是泛型 `impl Drop` 的每实例签名；匹配是 strict 的」，并解释了为什么不能把 `Holder[Bool]` 交给 `Holder[Int]` 的析构（LLVM verifier 不拦，body 会按错误布局写）。
- 结论：**codegen 的「析构签名按实例解析」已经写好**；缺的是 typeck 放行 + 实例键的登记 + 让这些 instantiation 进入 reachability（`collect_field_destructors` `emitter/mod.rs:6665` 会为可达类型的字段排析构，泛型实例登记齐后链路自然通）。

### 2.4 跨包析构链（`M6b` 的靶子）

已落地：依赖包里的 `impl Drop` 会进 `.qi`（`crates/ql-project/src/render.rs:227-270` 特判 Drop impl，无 pub 方法也写）；消费方编译时由桥生成转发 `impl`（`crates/ql-cli/src/dependency_bridge_drop_forwarders.rs`，`collect_dependency_module_drop_forwarders` `:283-341`）。

缺口（全部有探针）：

1. **gating 错**：转发只在 `dependency_extern_is_imported(imports, module, type)` 为真且本地名未被占用时生成（`:305-317`）。于是「依赖函数返回 `Res`、消费方只 `use dep.make_res`」→ 推断类型是 `Ty::Import` → `needs_drop` 不识别 → 50/55/57 `run=0`；补 `use dep.Res` + 标注后 50b `run=1`。
2. **参数化 Drop 不跨包**：52（`impl Drop for Slot[Int]`，消费方调 `new_int`/`new_bool`）`run=0`；54 直接报泛型函数桥未实现。
3. **字段所有权不随接口传递**：53/53b（`Wrap` 持有 `Res`，消费方拿 `Wrap`）`run=0`。`.qi` 只描述类型形状，没有「Wrap 的字段 owns Res」这一事实，消费方 codegen 生成不出 `Wrap` 的字段 glue。
4. **枚举 payload 全链路**：55/57 同上（即使单包 enum glue 做好，跨包还需 `.qi` 里的 variant payload 所有权）。
5. **消费者自补被孤儿规则挡**：56b 实测 ``impl Drop for dep.Res`` → ``Drop` can only be implemented for a type declared in this package, not for the dependency type `dep.Res``；56 是边界情形（`use dep.Wrap as Wrap` 之后 `impl Drop for Wrap` 被接受——说明 `.qi` 解析后 import 类型会被当成本包 item，语义需在 M6b 明确写死）。

## 三、语义定义（M6 契约）

以下规则一旦落地即冻结；`destructors.md` 的既有条款（§三 顺序、§四 条件析构、§五 早退出、§八 整值移动）继续有效，本 RFC 只做增量与两处修订。

### 3.1 drop glue 规则（按类型定义，编译期函数）

对任意类型 `T`，`needs_drop(T)` 与 `glue(T)` 定义如下：

- `needs_drop(T)`（是否必须登记析构）：
  - `T = Item{id, args}`：`owning_items[id]` 或 `targets[(id,args)]` 存在；
  - **新增**：`id` 是枚举且任一 variant 的任一 payload 字段满足 `needs_drop` → true；
  - `T = [E; N]`：`N` 已知且 `needs_drop(E)`；长度未知的数组不 owning（沿用）；
  - `T = (A, B, ...)`：任一元素 owning；
  - 其余（builtin、raw pointer、函数）：false。
- `glue(T)`（对 place 的析构动作，先自己后字段）：
  1. 若 `targets[(id,args)]` 存在：调用该析构（`move self`，按值传）；
  2. 再按类型析构「剩余部分」：
     - struct：字段**声明顺序**（39=102 口径）；
     - tuple：索引顺序；
     - array：索引 `0..N` **正序**（03=10203 口径；不要改成逆序）；
     - **enum：读 tag（`EnumLowering`/`enum_lowering` `emitter/mod.rs:6122`），按活跃 variant 只析构该 variant 的 payload，字段顺序同 struct 变体声明顺序**；
     - import 类型：交给转发析构（§五）。
- 不变量：`glue(T)` 对同一值至多执行一次；`glue` 是否执行由 per-local drop flag 决定（已实现），**M6a 不引入 per-field flag**。
- 析构函数与字段 glue 的顺序：析构体先跑、字段后跑（37 验证既有行为），枚举同规则。

### 3.2 move 后的旧值

- **整值 move**：源局部 `$drop_flag := false`；所有权归目标（局部/参数/返回/聚合）。这是既有行为，M6 不改。
- **聚合构造**：`Holder { value: t }` / `Maybe.Full(t)` / `[t, u]` 视为把操作数**搬进**聚合，源操作数的 flag 必须清掉；聚合局部自己登记析构。**M6a 要求枚举构造显式走这条路径**（今天 `lower_call_arg_operands` `lower.rs:3068-3091` 把 payload 留在来源局部且不登记——21/25 的 `run=0` 就是它）。
- **部分 move**：从带 glue 的类型里搬出字段/元素 → 拒绝（`31` 一类，既有规则）；析构函数体内的「搬字段」例外（G17）**在 M6a 取消**（§四.5）。
- **`x = x` / `x = pass(x)`**：目标已被 move 走（flag=false）→ 新赋值按 G7 规则重新置 flag，不重复析构；`x = pass(x)` 中参数由被调方负责（15/16 已证明单态化后正确），M6a 补 IR golden 固化。

### 3.3 重赋值时机

| 场景 | 规则 | 状态 |
| --- | --- | --- |
| `x = v`（局部 place） | 先按旧 `$drop_flag` 条件析构，再 store，再置 flag | **已实现**（06=102） |
| `x = x` / `x = f(x)` | 同上；被 move 后 flag 为 false 时跳过 | 已实现，补 golden |
| `obj.field = v` | **无条件**析构旧字段值（字段必已初始化，且带 glue 的类型不允许字段搬出），再 store | M6a 新增（g7b_field_assign 2→102） |
| `arr[i] = v` | **无条件**析构旧元素（数组要求全初始化；不引入 per-element flag），再 store | M6a 新增（g7b_array_assign 302→10203） |
| `*p = v`（raw pointer） | 不做旧值析构（指针不携带所有权） | 保持 |

### 3.4 scope exit

- 局部按**声明逆序**析构（01）；同一条声明里的多个局部按「后绑定先析构」；
- `defer` 在 drop 之前执行（07=701）；嵌套块内层先（09=201）；早退出/break 走清理块（33/34）；
- 数组元素按索引正序、字段按声明序（§3.1）；`defer` 顺序见 [destructors.md](./destructors.md) §五，不重复。

### 3.5 枚举专章

1. **析构**：按运行时 tag 只析构活跃 variant；unit variant 无操作。无 payload 的枚举仍可能因 own Drop 而 `needs_drop`。
2. **own Drop + payload**：先调 `drop(self)`，再按 tag 析构 payload（同 struct「先自己后字段」）。析构体**不得**搬走 payload（§3.2 修订），否则双重释放（38 就是反例）。
3. **payload 搬出**：M6a 维持「有析构的 payload 不能从枚举里搬出」的拒绝（22/23），因为 drop flag 只到整值粒度；整值绑定必须放行（30c 修复）。
4. **match**：`match v { ... }` 不移动 scrutinee；scrutinee 的析构仍发生在所在作用域出口（按 tag），因此**禁止**在 match 之后把一个「按值消费」的枚举再当已移动使用——M6a 把规则冻结为：枚举 scrutinee 视为借用读取，不消费；需要消费时用整值绑定/参数传递。
5. **构造所有权**：§3.2 的「聚合搬入」；`?` 传播路径（`renderer/mod.rs:3806` 一带）与 enum 构造同样处理。

### 3.6 panic 安全

- 现状：panic 是 trap（35：`run=0xC000001D`，即 `STATUS_ILLEGAL_INSTRUCTION`），**不 unwind、不析构**。这是 [destructors.md](./destructors.md) §十一 已写的非目标，M6 **不改变**。
- M6a 的硬约束是：panic 路径**不得**造成双重释放。trap 直接终止进程，天然满足；一旦将来引入 unwind（M6c 再议），必须同时引入「析构期间 panic = abort」并保证 cleanup landing pad 每个值只走一次。
- 析构函数内 panic：冻结为 abort（不递归、不继续析构）。M6a 只写进文档，不实现。

### 3.7 临时值与 `_` 语义（M6b1，2026-12-07 实测）

- 2026-12-07 之前：临时值不析构（08 `run=0`），每次写入即泄漏一个所有者。
- M6b1 落地后：**没有绑定接住、被丢弃的值**在丢弃点就地析构一次。覆盖三种语句形状：表达式语句（`make();`）、`let _ = ...`、语句位置的 `if` / 块表达式（两条分支合流后在汇合点析构）。实现复用 `CleanupKind::DropPlace`（`crates/ql-mir/src/lower.rs` 的 `discard_expression_needs_drop` 一族），codegen 与 runtime 零改动。实测：`ramdon_tests/executable_examples/135/136/137` 三种形状分别 exit 10 / 11 / 7，基线 `ad318e5e` 全部 exit 0（泄漏）。
- **`_` 的语义**：`_` 不是绑定，不进入作用域，`let _ = expr` 的唯一作用就是「丢掉这个值」——它既不复制值，也不把值留给作用域退出，所以必须当场析构一次（`crates/ql-mir/tests/discarded_value_drop.rs` 的 `let_underscore_moves_the_binding_and_drops_it_once` 钉住：来源绑定清 drop flag、丢弃点 `DropPlace` 恰好一次、作用域上的守卫析构保留给跳过 move 的路径）。`match` / `for` / 元组解构里的 `_` 仍然只是「这个位置不绑定」，值由被匹配值或迭代器负责，**不是**丢弃点：`emit_pattern_binding` 有 `let`、`for`、两个 `match` 臂四个调用点，只有 `let` 是「丢弃」，所以 M6b1 没有把析构统一挂在它里面。`let _ = go f();` 早由 typeck 诊断拒绝（`a task handle cannot be discarded with `_`; write `go f();` ...`），M6b1 不改变。
- **安全闸（保守判据，写在代码注释里）**：只有能证明「值在本处求值新建、所有权没有旁路」才插析构。排除形状：① `&self` / `self` 的**方法调用**——接收者怎么传只说明 `self` 怎么进方法，不说明返回什么；方法可以经裸指针交回调用方或别处 owner 仍持有的值（`std.array.Vec.at` 返回元素的按位复制），插析构就是双析构；`var self` / `move self` 的本地方法仍按方法体形状判定，跨包桥接方法的就地接收者自 M6b1.5 起单独裁量（见下条）；② `extern "c"` 声明（无函数体，跨包非泛型函数走这条）；③ 名字带 `__ql_bridge_` 前缀的函数（bridge 把依赖源码复制进消费者包做泛型特化，跨包一侧可能是按位复制）；④ 成员/索引/解引用投影、`&x`、`match`、`?`、闭包调用等无法证明新鲜的形状；⑤ 语句位置的裸局部名（`a;` 是 place 读，绑定自己的守卫析构负责它）。代价（M6b1.5 收窄后仍保留）：本地 impl 上把字段按位复制出来的方法调用、`extern "c"` 声明仍然不插析构——完整清单见 M6b1 报告 §被排除形状。
- **M6b1.5 跨包桥接方法的就地接收者（2026-12-08，实做）**：桥接把依赖包 `impl` 上的方法搬进消费者模块：泛型类型整块镜像方法体（保留原名，`pop` 就是它），非泛型类型的转发包装名字带 `__ql_bridge_` 前缀、仍按原规则排除。目标类型是桥接从依赖接口复制出来的 `extern` 结构/枚举（`Struct::is_extern` / `Enum::is_extern`）或以 `Ty::Import` 指名的外部类型——实现属于依赖包，消费方模块里的形状分析不可靠。对这些方法，只要接收者是 `var self` / `&mut self` / `move self`（就地借用或整体移走，返回值是从接收者存储里取出的那一份），`crates/ql-mir/src/lower.rs` 的 `bridge_method_owns_fresh_result` 保守按「新所有者」放行；`&self` / `self` 仍排除。**不会二次析构**：该判定只在 `droppable_discard` 的丢弃点被询问，值只在那里析构一次；接收者剩余字段仍由作用域清理负责。`.qi` 格式未变——`.qi` 就是依赖公开面的 Qlang 源码文本（`InterfaceArtifact`），本切片只读它，不新增字段。实测待 tester：`target/tester/B7probes/proj_vec2` 由泄漏（exit 0）变为 exit 1；项目示例 `ramdon_tests/executable_examples/178_cross_package_discarded_owning_method` 的 `expected_exit = 1`。残余理论风险（limitations）：消费方对桥接复制的 `extern` 类型手写固有 `impl` 且返回接收者字段副本时会被误判；本仓与探针均无该形态，见 M6b1.5 报告 §风险。
- 明确不覆盖（留给后续切片，M6b1 不动）：`for` 的 iterable/item 临时值（`TerminatorKind::ForLoop` + item 绑定有自己登记的析构，重复插就是双析构，见 §3.4）；**返回位置的枚举构造**（`Option.Some(local)`）：依赖泛型体里 `Ty::Import` 的 `needs_drop` 恒为 false，来源 flag 不清，是跨包 52/53 双析构的根因，M6b1 既然不碰返回值就不扩这个面，留给 M6b-2；返回/形参/回调交回的值（没有「丢弃」这件事）。
- 验收（2026-12-07 实测，基线 `ad318e5e`）：MIR 单测 `crates/ql-mir/tests/discarded_value_drop.rs`（10 passed，含 `&self`/`var self`/`move self`/`extern`/bridge 前缀五种排除形状的负向断言；M6b1.5 追加两条：桥接 `extern` 接收者 `var self` 的丢弃析构、`&self` 仍不析构）；IR 金样 3 例（`discarded_value_drop` / `let_underscore_move_drop` / `discard_in_if_else`，`crates/ql-cli/tests/codegen_discarded_value_drop_ir.rs`）；可执行样例 135/136/137；包模式样例 `examples/discard-report` 双跑 `ql check` exit 0、`ql run` exit 10（基线 0）。`target/m6c` 的 P1–P10 探针逐项与基线一致（P4=0、P6=0 不变），即 M6b1 没有给按值实参/返回位置新增析构（M6c 的 G1–G3 闸）。
- 但 M6a 必须保证「枚举/聚合构造时的操作数所有权」按 §3.2 转移，避免引入新的双析构：今天 21 的 IR 显示操作数局部根本没有 drop flag（`run=0`），所以加 glue 后只会从「0 次」变「1 次」，不会变「2 次」；仍要求 M6a 显式清操作数 flag，防止将来临时值析构落地时双析构。M6b1 实测该前提仍成立：`Box2 { item: leaf };` / `[make(3), make(4)];` / `let _ = Box2 { item: leaf2 };` 三种丢弃聚合体各有且仅有一次析构（exit 1234），说明聚合构造确实清掉了操作数 flag。

## 四、M6a：最小集（单包泛型 Drop + 枚举 glue）

### 4.1 范围

单包内：

1. `impl[T1..Tn] Drop for Type[args]`，`args` 由 impl 泛型参数（`T`）或具体类型/嵌套（`Slot[T]`、`Pair[Int, T]`）组成，支持任意嵌套；
2. 泛型 impl 的每个**实际使用到的实例**各有一个析构函数（单态化）；
3. 枚举 `impl Drop` + 枚举 drop glue；
4. §1.3 的 P0/P1 修复（38、30c、G7b、18）。

**不在 M6a**：跨包（M6b）；per-field drop flag；临时值；panic unwind；`String`/容器迁移。

### 4.2 typeck（`drop_impl.rs`）改动

1. **删掉拒绝**：`drop_impl.rs:360-371` 的 generic 分支改为「允许，稍后按实例登记」；`:433-436` 的 `Ty::Generic` target 规则保留（`impl Drop for T { }` 仍非法）。
2. **按实例登记**：
   - 现有 `check_drop_impl` 对具体 target 走一遍、插一个 key。泛型 impl 改为：先 `lower_type(target)` 得到 `Ty::Item{args}`（args 里可能含 `Ty::Generic`），再遍历 `checker.known_types()`（`checker.rs:225-234`）里所有同 item 的 `Ty::Item{args'}`，用 `args` 解出 substitutions，逐实例 `insert(item, args', target)`；同时每个 key 做重复检查（`:395-410` 的 `drop_target_spans` 逻辑复用，key 仍是 `(item,args)`）。
   - 实例集合 = 本包 `known_types` 里出现过的 `Ty::Item`（含局部、表达式、模式）；**这是 M6a 的限制**：只写不用的实例不会生成析构（可接受；缺实例时 `check_drop_glue_signatures` 会报错而不是静默漏，见 4.4）。
3. **枚举进 owning**：`collect_owning_items`（`:68-96`）增加 `ItemKind::Enum` 分支：任一 variant 的任一 payload 字段 `needs_drop` → owning。注意与「own Drop 是实例属性」的注释保持一致：owning 只描述「声明层面有东西要拆」。
4. **诊断文案**：把「generic Drop 不支持」换成真正会发生的错误——实例无法展开（target 不是具名 item）、实例重复、析构签名不符。

### 4.3 单态化（`mono.rs`）

- `block_instantiations` 已经遍历 impl/extend，Drop impl 是普通 impl，**无需新增机制**；需要确认 Drop impl 的 `drop` 方法走「每实例 lower 一份」路径，并且 `receiver_ty` 被设为 `Ty::Item{args'}`（`FunctionSignature.receiver_ty`，`layout.rs:112-135`）。
- 已知不一致要修：探针 18 说明 **impl 方法体内的泛型局部**没有登记 drop（free 函数 15/17 有）。差异在 lower 的「泛型体按 substitutions 重 lower」路径；M6a 要让 `__ql_bridge_local_*` 对 impl 方法实例一视同仁（查 `legacy_hooks.rs`/`lower.rs` 的 body re-lowering 入口，与 15/17 的成功路径对齐）。

### 4.4 codegen（renderer/emitter）

1. `check_drop_type_signatures`（`emitter/mod.rs:834-863`）：`Ty::Item` 分支扩为
   - struct：现有字段递归；
   - enum：递归每个 variant 的每个 payload 字段（字段 lowerings 用现有 enum payload 信息，`EnumLowering`，`emitter/mod.rs:6122`；若没有 per-variant 字段 lowerings，新增 `enum_variant_field_lowerings(variant) -> Vec<FieldLowering>` 复用 `struct_field_lowerings` 的字段类型替换逻辑 `:6098-6120`）。
2. `render_field_drops`（`renderer/mod.rs:576-633`）：`Ty::Item` 分支改为先区分 struct/enum；enum 走新增 `render_enum_drops`：
   - 取 tag（`enum_lowering.storage`/tag offset，`renderer/mod.rs:1388-1402` 的 match lowering 已证明能读 tag）；
   - 生成 `switch tag`，每个 variant 分支内对 payload 的每个 owning 字段调用 `render_value_drops`（payload 地址用 `enum_variant_payload_ptr`，`renderer/mod.rs:1828-1840` 已有 helper）；
   - 注意：这是 cleanup 路径里的一段代码，不能依赖 match 的普通 lowering（避免借用/临时语义串味）；建议抽公共 helper 给「取 payload 地址 + 遍历字段」用。
3. `render_drop_glue`（`:558-575`）：顺序不变（有 own Drop 先调析构，再 `render_field_drops`）；enum 自然接上 `render_enum_drops`。
4. 若某个 `needs_drop` 类型的实例没有 lower 出析构签名，`check_drop_glue_signatures`（`emitter/mod.rs:814`）会报「destructor reached by drop glue should be collected」——M6a 依赖它把「漏实例」暴露成编译错误而不是静默漏。

### 4.5 borrowck（`crates/ql-borrowck/src/analyze.rs`）

1. **30c 误报**：`reject_enum_payload_move`（`:1166-1206`）中，若 `droppable_pattern_binding_ty(pattern)` 返回的类型与 `pattern_ty`（scrutinee 的枚举类型）相同 → 这是整值绑定，不是 payload 搬出，直接放行；或在 `droppable_pattern_binding_ty`（`:1210-1234`）的 `Binding` 分支加「绑定类型 == 匹配值类型则跳过」。
2. **G7b 字段/元素重赋值**：`lower.rs` 的赋值 lowering（`:2131/:2290` 是局部路径）扩到带 projections 的 place：store 前若 `needs_drop(place_ty)`，无条件 `render_value_drops` 旧值（MIR 侧：`RunCleanup`/内联 drop 调用）。目标 `g7b_field_assign=102`、`g7b_array_assign=10203`。
3. **38 双重释放**：两种方案二选一，**M6a 取 (a)**：
   - (a) 恢复「析构函数体不得搬出 self 的字段」（撤 `:937-1024` 的 G17 例外与 `:1034-1039` 的放行），诊断定位到搬出点，文案指明「析构体只读字段；要转移所有权请用后续的 mem::take」。代价：0.5–1 人日；探针 38 → `check=1`；`destructors.md` §八 需同步修订。
   - (b) per-field drop flag（MIR 给字段登记 flag、codegen 按 flag 条件析构）→ 2–3 周，归 M6c/后续。
4. **枚举整值绑定/参数**：`?`、`match` 之后对枚举的 move 检查沿用现有「有析构类型只能整值移动」规则，仅修 30c 一类误报。

### 4.6 验收矩阵（M6a 完成后必须全绿）

**Layer 1 — typeck 诊断**（`crates/ql-typeck` 单测 + `fixtures/typeck/fail`）：
- `impl[T] Drop for Box[T]` 接受；`impl Drop for T` 仍拒绝；重复实例拒绝；析构体搬字段拒绝（38）。
- 30c 纯绑定放行；22/23 payload 搬出仍拒绝。

**Layer 2 — IR golden**（`tests/codegen/pass/*.ll`，断言出现/不出现具体 `call void @...drop` 与 `switch`）：
- `generic_drop_instantiation.ll`：`Box[Leaf]` 有析构调用、`Box[Int]` 无；
- `enum_drop_glue.ll`：tag `switch` + 每 variant 一个 payload 析构调用；
- `enum_own_drop_then_payload.ll`：先 `@drop` 后 payload 析构；
- `enum_construct_moves_payload.ll`：构造后来源局部无 drop flag；
- `field_reassign_drop_old.ll` / `array_reassign_drop_old.ll`：store 前有旧值析构；
- 既有的 `reassign_drop_old_value.ll` 不得变化（G7 回归）。

**Layer 3 — run 行为**（62 探针矩阵重跑，脚本化断言退出码）：

| 探针 | 今日 | M6a 目标 |
| --- | --- | --- |
| 10/51 泛型 Drop | check=1 | check=0，`Box[Leaf]` run=1、`Box[Int]` run=0 |
| 18 generic method | 0 | 1 |
| 21 enum payload leak | 0 | 1 |
| 24 enum in array | 0 | 102 |
| 25 enum payload temp | 0 | 1 |
| 26 enum return | 0 | 1 |
| 27 enum struct variant | 0 | 1 |
| 30b enum own drop | 0 | 0（无 payload 时无操作；补一个带 payload 版本 → 1） |
| 30c enum binding | check=1 | run=1 |
| 38 destructor body move | 101 | check=1（方案 a） |
| g7b field assign | 2 | 102 |
| g7b array assign | 302 | 10203 |
| 12/13/14/15/16/17/20/32/33/34/37/39/47 | 见 §1.1 | 不变 |
| 01/02/03/04/05/06/07/09 | 见 §1.1 | 不变 |

### 4.7 M6a 实施记录（2026-12-07，分支 `m6-drop-glue`）

落地顺序与提交：`877131f0`（§4.5 的 30c + 38 方案 a）、`d045551f`（§4.5 的 G7b，新增 MIR `CleanupKind::DropPlace`）、`75cfc09c`（§4.2/§4.3 的泛型 Drop 按实例登记 + 18 的整值搬入修复 + 部分搬出拒绝）、`0e046431`（§4.4 的枚举 drop glue），最后一条补枚举变体构造的所有权转移（`lower.rs` 的 tuple-variant 构造从「payload 留在来源局部」改为 `emit_move_clears`，否则 payload 会被「来源局部 + 枚举」析构两次）。

**typeck（`drop_impl.rs`）**：删掉 generic Drop 拒绝；`check_module` 增加 `known_types: &[Ty]`，泛型 target 的每个参数用 `generic_type_substitutions` 解出实例后逐 `(item, args)` 登记并做重复检查；`impl Drop for T` 仍拒绝（`Ty::Generic` target）；`collect_owning_items` 增加 `ItemKind::Enum`（任一 variant payload 字段 `needs_drop` → owning）。`needs_drop(enum)` 因此对「payload 拥有值」的枚举为真——这正是枚举 glue 的入口条件。

**borrowck（`analyze.rs`）**：30c 误报修复 = `reject_enum_payload_move` 不再把「绑定整个枚举值」当成 payload 搬出（`payload_ty == pattern_ty` 放行）；38 收回 G17 例外；G7b 在 MIR 层新增 `CleanupKind::DropPlace { place, ty }`，重赋值带投影的 place 时先对旧值跑一次 drop（`102`/`10302`）。

**codegen（`renderer/mod.rs`、`emitter/mod.rs`）**：`render_field_drops` 的 `Ty::Item` 分支先问 `enum_lowering` 区分 struct/enum；新增 `render_enum_drops`（读 tag、`switch` 到活跃 variant、按字段顺序析构 payload，`switch` 之后继续在同一块里执行块尾终结指令，所以 cleanup 块仍是直线代码）与 `ValueSlot`（payload 字段没有 MIR place，只能按指针走析构）；`render_destructor_call` 拆出按已加载值的版本；reachability 与 `check_drop_type_signatures` 递归枚举 payload 字段。

**验收（§4.6）实际结果**：10 行不变；30c `check=0 run=1`；38 `run=101 → check=1`；21/24/25/26/27 = 1/102/1/1/1；30b 带 payload 版本 `run=1`；g7b field/array = 102/10302；12/13/14/15/16/17/20/32/33/34/37/39/47 不变；01–09 不变。偏离两处，均为有意：
1. **18**：RFC 目标 `run=1`（per-field drop flag），实际是**按实例拒绝**——`impl` 方法体只 lower 一份泛型 MIR，渲染器无法知道某个字段在当前实例化下是否已被搬走，因此对「`needs_drop` 的泛型聚合」的部分字段搬出在实例化时给编译错误（`pkg18b` 从双 free 的 `101` 变成诊断）。真正的 `run=1` 需要字段级 drop flag，归 M6c。
2. **10/51 实例登记**：只登记 `known_types` 里出现过的 `Ty::Item`（§4.2 的限制，lead 决策 ② 接受）——泛型 Drop 只在「本包出现过该实例类型」时有析构函数；只写不用的实例不生成析构，`Box[Int]` 无析构、`Box[Leaf]` 有。
3. 枚举 payload 搬出（22/23）仍拒绝；枚举自己的 `Drop` 先于 payload 析构（`enum_own_drop_then_payload.ll`）。

**残留风险**：临时值仍不析构（§3.7，M6a 之外）；跨包（M6b）；`known_types` 实例集合依赖类型注解/用法（`let v: Box[Leaf] = ...` 才能登记，纯字面量推导可能漏）；带析构值的 move 语义仍按整值走，`Box[Leaf]` 里的 `T` 字段类型在泛型体内是 `T`，字段级 drop flag 未做。

**P2a 复核（2026-12-08，基线 `eb40dab5`）**：M6a 的枚举 glue 在 P2a 复核中未发现行为缺口。11 个 `ql run` 探针全部符合预期：逐 variant 析构（单字段/双字段/空 variant）、嵌套枚举、泛型枚举实例、`?` 沿嵌套 scope 链析构已拥有局部并搬出 error payload、重赋值析构旧值、数组/元组聚合里的枚举（按逆声明顺序退出）、struct 字段中的枚举，以及**仅凭 `pub extern enum` 接口声明**的依赖形状（payload 仍被正确析构）；`match` 里按值搬 payload 的拒绝对泛型实例同样生效。留存的验收：`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`、`178_sync_question_mark_drops_owned_locals.ql`、`179_sync_extern_enum_payload_drop.ql`、`tests/ui/drop_move_enum_payload_generic.{ql,stderr}`、`fixtures/codegen/pass/enum_question_mark_drops_owned_locals.ql`（IR 黄金由 tester bless）。未定性的观察项：`enum Outcome[V,E]{Ok(V),Err(E)}` 以 `V=Void` 构造 `Outcome.Ok(())` 在单文件里报 `expected Void, found Void` / `found ()`，与 `fixtures/codegen/pass/result_void_payload.ql` 的表面形状不一致；非 P2a 范围，留作观察。

### 4.8 M6b2 部分移动：按叶子跟踪（2026-12-07，分支 `m6b2-drop-completeness`）

§4.7 偏离 1 说 G18（`pkg18b` 部分字段搬出双 free）在 M6a 是**按实例拒绝**：一份泛型 MIR 不知道实例化后哪个字段已被搬走。M6b2 把这条拒绝换成**运行期按叶子标志**，并把"部分搬出"从错误变成受跟踪的移动。

**机制。** typeck `DropImpls::owning_leaf_paths(&Ty) -> Option<Vec<(StaticPath, Ty)>>` 把类型的析构叶子枚举成静态路径（`Field(name)` / `TupleIndex` / `ArrayIndex`；`Ty::Generic` 与不可再拆的内建 owning 类型本身是叶子；`MAX_PARTIAL_LEAVES = 32`）。枚举、动态长度数组、超过预算返回 `None`，维持整值语义（枚举 payload 搬出仍归 M6c）。MIR 侧 `MirBody::partial_drops: HashMap<LocalId, Vec<PartialDrop>>`、`PartialDrop { path, place, ty, flag }`，新增 `CleanupKind::DropPart { place, ty, flag }`：对"那个叶子的 place"跑一次 `render_value_drops`，由叶子 flag 守卫。lowering **惰性安装**——整值 `CleanupKind::Drop{local}` 照旧登记，第一次从该局部搬走一个 owning 叶子时才把整值 cleanup 原位替换成 N 个 `DropPart`，整值 flag 复用给第一个叶子、其余叶子新分配 flag（未发生部分移动的类型 IR 逐字节不变）。整值 move 清所有叶子 flag，投影 move 只清路径前缀匹配的叶子；投影重赋值把旧值析构收窄到被覆盖的叶子，并用新值重新置位。borrowck `reject_field_move_out_of_a_drop_type` 只在"静态路径 + `owning_leaf_paths` 有值 + 该 body 确实登记了叶子"时放行，自有 `Drop`、枚举 payload、动态下标、`move self` 接收者仍拒绝；codegen `check_partial_field_moves` 的实例化期闸门同样只放行静态路径，并按实例对容器 ty 做 `check_drop_type_signatures`（R1）。

**为什么不能用类型级 glue。** 析构 glue 是按"类型/实例"生成的、入参只有值本身：它不知道某个字段此前是否已经被搬走。部分搬出后继续整值跑 glue 就是双 free，不跑就是泄漏；要改对，要么给 glue 加"已搬走掩码"参数（改 ABI/`.qi`，且每条路径都得带着掩码走），要么把判断放回 MIR——后者已有 flag 局部和分支机制，M6b2 选后者，glue 保持不变。

**实测**（基线 92321abd 二进制 vs M6b2 二进制，13 个探针；原 46 探针源码在磁盘清理中丢失，其基线记录 `target/m6b2impl/probes/baseline_92321abd.txt` 仍在）。数字是 `ql run` 的退出码，也就是析构日志（`log = log*100 + stamp`）：

| 形状（探针） | 基线 92321abd | M6b2 |
| --- | --- | --- |
| struct 字段搬出（f4/f22/t1 同构） | 拒绝 | `102` |
| 搬出后覆盖同一字段（n1；f2/f7 同构） | 拒绝 | `10502` |
| tuple slot 搬出（n2；f5） | 拒绝 | `102` |
| 嵌套字段搬出（n3） | 拒绝 | `102` |
| 定长数组元素搬出/覆盖（n4；f3/f6/f8/f20 同构） | 拒绝 | `10502` |
| 泛型实例 `Box[Leaf]` 字段搬出（n5） | 拒绝 | `102` |
| 形参字段搬出（n10） | 拒绝 | `201` |
| 连续两次字段搬出（n7） | 拒绝 | `201` |
| 搬出后整值再用（n9；f22 同构） | 拒绝 | 仍拒绝（used after move） |
| 循环内元素搬出（n8） | 拒绝 | 仍拒绝 |
| 动态下标搬出（dyn2；f15 同构） | 拒绝 | 仍拒绝 |
| 常量下标搬出（dyn/dyn4，`let i: Int = 0`） | 拒绝 | `102`（按静态路径放行） |
| 无析构 `Box[Int]`（n6） | `2` | `2`（不变） |

MIR 5 个新金样（`partial_move_drop_field` / `partial_move_drop_array_element` / `overwrite_after_move` / `nested_field` / `generic_instantiation`）锁住 flag、分支与部分析构的形状；既有 `drop_glue*.ll`、`drop_whole_value_move.ll` 零 diff，2 个含部分移动的泛型金样各只 +1/+2 行 flag clear。可执行例子 `161_sync_partial_move_drop_completeness.ql`（9 个 stage，退出码 42）在真实析构日志上验收。

**边界（仍属 M6c/后续）**：叶子预算 32；枚举 payload 搬出与"枚举内字段"不动；`move self` 接收者保守拒绝；动态下标不跟踪（下标静态化后按静态路径放行）；临时值析构（§3.7）不变。

### 4.9 M6c2b 投影 iterable 的消费型 for（2026-12-07，分支 `m6c2b-iter-consume`）

M6c2a 的消费型 `for` 只认整值 iterable：`for_consume_plan`（`crates/ql-mir/src/lower.rs:1654`）在 iterable 是投影时直接 `return None`，循环退回「拷一份再遍历」的旧路径（`lower.rs:1578-1640`）。旧路径里 M6c2a 的循环体只析构 item，旧路径的 copy cleanup 又析构一遍，`&self` 方法里的 `for x in self.items` 因此在 malloc/free 载荷上退化为堆破坏（审计探针 p08b，`0xC0000374`）——typeck 对同类 `let copied = self.items` 本来就会拒绝（`cannot move out of field ... has a destructor`），是 `for` 漏了同一条规则。

**机制。** lowering 在循环 preheader 把投影 move 进一个新的循环临时量：`prepare_for_consume` 用 `projected_for_consume_plan` 生成 `Assign temp = <projection>`（`emit_move_clears` 清掉被搬走叶子的内容与 flag），再对 `temp` 复用 M6c2a 的整值消费（`for_consume_plan` + `DropRemaining`）。元素类型由新函数 `iterable_element_ty` 单点推导（从 iterable ty 剥到数组/元组元素），投影计划和物化都在 `prepare_for_consume` 里完成。投影基必须是有静态路径的局部 / 形参 / `self`：借用接收者（`&self`/`&mut self`/`var self`）、自有 `Drop` 容器、`move self`、动态下标 / `Deref` 投影交给 M6b2 的 `reject_field_move_out_of_a_drop_type` / `reject_move_of_a_borrowed_receiver` / `consume_droppable_place` 精确拒绝（`cannot move out of field ...`），不再静默走 copy。

**为什么物化而不是扩展 `DropRemaining`。** 剩余析构要知道"已消费到第几个元素"，数组下标是运行期值；M6b2 的静态叶子 flag 表达不了"运行期第 i 个元素已搬走"。物化成临时量后，`for` 仍只面对整值 place，整值 flag 的清除（含部分移动的前缀匹配）完全复用 M6b2 既有机制，新增逻辑只在 lowering 的循环准备阶段（约 130 行），IR 形状与 M6c2a 一致。

**实测**（审计探针 `target/dropaudit/probes` 与 M6c2a 同构的 `ql run` 退出码/析构日志）：

| 形状（探针） | 基线 7bb307e8 | M6c2b |
| --- | --- | --- |
| `&self` 方法里 `for x in self.items`（p08） | `1020102` | 诊断并拒绝 |
| 同上，malloc/free 载荷（p08b） | `0xC0000374` 堆破坏 | 诊断并拒绝 |
| 本地 `h.items`（p10） | `1020102` | `102` |
| 元组投影 `self.pair`/本地 `pair.items.1`（p15） | `1020102` | `102` |
| 深投影 `self.inner.items`（p25） | `1020102` | `102` |
| 跨包 import 类型的投影（app_loop_proj） | `1020102` | 诊断并拒绝（`Ty::Import needs_drop=false` 属 P1、另修，见下） |
| 局部字段 / 深投影 / 元组槽 / 形参字段（q01/q02/q03/q04/q08/q10/q11） | `1020102` / 诊断 | `102` |
| `break` 后剩余元素（t6） | 双析构 | `304`（元素 1,2,3 各一次） |

被拒绝的 P0 探针是「精确诊断」而非缺口：p08/p08b/p15/p25 都写在 `&self` 方法里（借用接收者，M6b2 语义拒绝），p28 的容器 `impl Drop`（自有析构不能搬字段），跨包 `app_loop_proj` 的 `Ty::Import` 目前 `needs_drop=false`（P1 跨包所有权事实，另一 workstream）；这些形状在基线上分别是双析构 / 堆破坏，现在统一变成 `cannot move out of field ...` 的编译期诊断。

回归 4 层：MIR 3 单测（`drop_lowering.rs`：临时量 + 整值 flag + `DropRemaining`；深投影；元组槽）、borrowck 6 单测（`&self`/`var self`/`move self`/自有 `Drop`/动态下标拒绝、元组槽放行）、可执行例子 `162_sync_for_loop_consumes_projected_iterable.ql`（7 stage，退出码 42，覆盖局部/深投影/元组槽/形参/`break`/`return`）、IR 金样 `for_consume_projected_iterable.{ql,ll}`。

**边界**：投影基必须是局部/形参/`self`（动态下标、`Deref` 拒绝）；容器 `impl Drop` 时不能搬字段（沿用 M6b2）；`&self`/`&mut self`/`var self` 接收者保守拒绝；临时值析构（§3.7）不变。**异构 tuple 不是本单的缺口而是类型错误**：typeck `iterable_item_ty` 要求元组元素两两 `value_compatible`（`crates/ql-typeck/src/typing.rs:7670-7725`），`for x in (a, 1)` 今天就报 `cannot iterate over a value of type ...`（`current-supported-surface.md:90`、`typing.rs:2034` 已锁）；真正的异构消费需要按元素类型分别实例化循环体（同一份泛型 MIR 无法承载 `T0`/`T1`），属架构级改动，未做。`Vec` 仍不可迭代：库类型无类型级长度，`DropRemaining` 无法静态展开，需要动态长度析构循环（与 M6c 的枚举 payload、动态数组同批），本单未动 stdlib。

## 五、M6b：跨包析构链

### 5.1 `.qi` 要补的所有权事实

现状 `.qi` 是「逐模块接口源码文本」（`crates/ql-project/src/render.rs`；Drop impl 特判 `:227-270`；解析 `crates/ql-project/src/interface.rs:84-165`，含 `// qlang interface v1` 版本头、`// package:`、`// source:` 分节）。M6b 需要：

1. **泛型 Drop 声明**：`impl[T] Drop for Box[T]` 的声明与实例化方式（按 M1 的方法表格式写，避免二次格式变更）；
2. **所有权事实**：每个类型的 `owns: bool`（即 typeck 的 `needs_drop` 推导结果），至少对「有字段/有 Drop」的类型；枚举补 variant payload 的 owns 信息；
3. **实例析构表**：`(item, args) -> bridge 函数名`，参数化 Drop（`Slot[Int]`）也进表；
4. `.qi` 版本号 bump（`interface.rs:92-101` 的版本检查要能提示「请重新 build 依赖」）。

### 5.2 消费方与桥

1. **消费方 needs_drop(Import)**：MIR/codegen 解析 `.qi` 后把 `Ty::Import` 的 owns 置位；`needs_drop(Ty::Import)` 从「false」变成「按 .qi 事实」。这直接修 50/55/57。
2. **转发 gating 重写**：`dependency_bridge_drop_forwarders.rs:305-317` 不再依赖「源码 import 类型名」，改为「`.qi` 声明该类型 owns 或消费方值类型是该类型」；重名/占用时改名而不是整条转发不生成。
3. **字段 glue 跨包**：消费方 codegen 的 `struct_field_lowerings` 对 `Ty::Import` 类型也要能拿到字段表（`.qi` 已渲染全部字段，`render.rs:133-156` 含私有字段，仅可见性标注）；跨包字段析构由消费方 glue 递归生成，或由依赖包提供 `__ql_bridge_drop` 转发（两者选一，推荐后者：布局在依赖包，消费方按 `.qi` 字段表递归，二者一致性由 IR golden 锁）。
4. **泛型函数桥**：54 的阻断（`ql run` 无法合成泛型 public 函数桥）是 M6b 前置，需在 `dependency_bridge*` 里支持泛型函数实例转发。
5. **孤儿规则**：明确冻结——`impl Drop for dep.Type` 一律拒绝（56b 文案保留）；`use dep.Type` 后在 `.qi` 里视为本包 item 的行为**不是公开语义**（56 的边界情形），M6b 写进文档并加测试固定。

### 5.3 M6b 验收

- 跨包 11 探针：50/55/57 → 1；52 → 1；53/53b → 1；54/54b → 1；56b 诊断保留；56 行为按 5.2.5 冻结；
- 依赖 A→B→C 三级链：C 的 Drop 值经 B 返回给 A，在 A 内析构一次（新探针，M6b 必加）；
- 跨包 IR golden：消费方对 import 值的 `call @__ql_bridge_drop_*` 与字段递归顺序；
- `cargo test -p ql-cli` 的 project/interface 相关套件全绿。

## 六、M6c：硬化、迁移、非目标

1. **per-field/元素 drop flag**：可选；把 38 的「禁止」升级为「允许并安全」（mem::take 类 API 的前置）。
2. **临时值析构**（08）：需要 MIR 的临时作用域与「值被 move 出临时」的完整规则；与 `?`、方法链、`match` 临时一起做。
3. **panic unwind**：landing pad + cleanup + 「析构中 panic=abort」；工作量大，先保持 trap。
4. **stdlib 容器迁移**：`Vec`（`stdlib/.../array.ql:290` 的 `free_vec` 类手写释放）、`Map`、`Box`、`Mutex`/`Atomic`、`chan` 改为 `impl Drop` 并删除手写 `free_*`；**必须等 ownership P2 的 String 所有权切换**，否则 `String` 元素双释放。
5. **枚举 variant-aware drop flag**（M6c 之后）：允许 payload 搬出、match 部分消费。
6. **性能**：glue 内联 vs 共享函数；tag switch 代码膨胀；用 IR golden 只锁语义、性能单独测。7. **for 循环消费语义（M6c2a，2026-12-07 实测）**：`for` 遍历定长数组 / 同构 tuple 且元素拥有析构时，循环入口接管 iterable 所有权；每轮元素由 item 析构，`break`/`return` 时只析构未消费后缀。实现上没有落 per-element 运行时标志：数组用 loop header 已有的运行时 index slot 做剩余循环，tuple 用 `TupleIndex` 静态链；MIR 新增 `CleanupKind::DropRemaining` + `MirScope::remainder_drops`，裸 cleanups 只在 `break`/`return` 作用域出口运行（正常耗尽时后缀为空）。probe：c1/c3/c8/c12/c13/c22 由 `1020102` → `102`，c10 `10203`、c14 `1020304`、c18 `304`、c9 `3040102`；borrowck 同时把消费型循环当整体 move（c23 写 iterable、c11/c15 循环后再用均报 span 诊断）。**未做**：异构 tuple 与投影 iterable（如 `for x in self.field`）仍走 copy 路径，元素双析构保留到 M6b2/M6c2b（M6c2b 已修复投影 iterable，见 §4.9；异构 tuple 证实为类型错误、非 copy 路径缺口，见 §4.9）；per-field flag 与 panic unwind 仍按 §六 原计划。

## 七、分阶段与排期

| 阶段 | 内容 | 人日（单） | 前置 | 关键验收 |
| --- | --- | --- | --- | --- |
| M6a-1 | typeck 放行 + 实例登记 + 枚举 owning + 18 修复 | 4–5 | 无 | 10/51/18/30b 探针 + 单测 |
| M6a-2 | 枚举 glue（renderer/emitter）+ 构造所有权 | 4–5 | M6a-1 | 21/24/25/26/27 IR golden |
| M6a-3 | borrowck：30c、G7b、38（方案 a） | 2–3 | M6a-1 | 30c/38/g7b 三探针 |
| M6a-4 | 回归矩阵 + 文档 | 1–2 | 1–3 | 62 探针全绿 + destructors.md 修订 |
| **M6a 合计** | | **11–15** | | |
| M6b-1 | `.qi` 所有权事实 + 版本 bump | 3–4 | **M1 .qi 方法表定型** | 接口 golden |
| M6b-2 | 桥 gating 重写 + 字段/枚举跨包 glue | 4–5 | M6b-1 | 50/52/53/55/57 探针 |
| M6b-3 | 泛型函数桥（54）+ 三级链探针 | 1–2 | M6b-2 | 跨包矩阵 |
| **M6b 合计** | | **8–11** | | |
| M6c | per-field flag / 临时值 / panic / stdlib 迁移 | 10–15 | ownership P2 | stdlib 全量 + 新 IR golden |
| **M6 合计** | | **29–41 人日（≈6–8 周单人）** | | 与 [ergonomics-mechanisms.md](./ergonomics-mechanisms.md) §六「XL 5–8 周」一致 |

**建议排期**：

1. **M6a 在 M2 静态派发合并后立刻开工**（M2 正在 `target/m2impl/wt` 上做，触点 `trait_impls.rs`/typeck dispatch 与 M6a 的 `drop_impl.rs` 相邻；要么 M2 先合，要么约定 `drop_impl.rs` 由 M6 独占、M2 不动它）。
2. **M6b 晚于 M1**（M1 在 `target/m1/wt` 做 `.qi` 方法表/方法自动发现；M6b 的 `.qi` 扩展必须按 M1 定稿格式写）。
3. **M6c 晚于 ownership P2**；M6c 与 M6b 可并行（M6b 是编译链，M6c 是 stdlib/硬化）。
4. 与 G7/G17 的关系：G7 已落地（本文只做回归）；G17 的「析构体搬字段例外」在 M6a 收回（38），需同步改 `destructors.md` §八。

## 八、与 M2 trait 静态派发、M1 接口方法表的交互

### 8.1 与 M2（trait 静态派发）

- `Drop` 是**编译器已知名字**，不是普通 trait：`impl Drop for X` 不进 trait 方法解析（[destructors.md](./destructors.md) §二），析构调用由 drop glue 直接按 `MethodTarget` 调用。因此 **M2 的静态派发不改变 Drop 的调用方式**；M6a 不需要 M2 的 trait 解析器。
- M2 会改 impl 匹配/替代子（substitutions）的实现路径（`trait_impls.rs`、`MethodTarget` 解析）。泛型 Drop 的「按实例登记」需要同一套 substitutions 工具；**建议复用 M2 的 `Ty` 替代实现，而不是在 `drop_impl.rs` 里再写一份**。若 M2 先合，M6a 直接调用；若并行，M6a 先用最小版本（只处理 `Ty::Generic -> Ty` 直接替换），M2 合并后再收敛。
- M2 的泛型约束（`T: Display`）与 Drop 无交互：`impl[T] Drop for Box[T]` 不允许（也不需要）where 子句；M6a 在语法层拒绝带约束的 Drop impl，诊断写清楚「析构不能有条件」。

### 8.2 与 M1（`.qi` 接口方法表、方法自动发现）

- 现状 `.qi` 已经把 `impl Drop` 写进接口（`render.rs:227-270`）；M1 会把方法表结构化/扩展自动发现。M6b 的泛型 Drop 声明与 `owns` 事实必须按 **M1 定稿后的 `.qi` 格式**增量写，否则要改两遍。
- M1 的「方法自动发现」不能让 `drop` 变成可调用方法（`check_destructor_not_called` 已挡住，42）；M1 改造方法表时要保留这条特判。
- 依赖包 `.qi` 里的 Drop 转发名（`__ql_bridge_drop_<module>_<type>`）是跨包 ABI 的一部分，M1/M6b 都要保持稳定命名（改名前加版本）。

## 九、风险与暂缓

| 风险 | 等级 | 表现 | 缓解 |
| --- | --- | --- | --- |
| 析构体搬字段 → 双重释放 | **P0** | 38 `run=101`（今天就会静默双释放） | M6a 方案 (a) 直接拒绝（0.5–1 人日）；per-field flag 作为 M6c |
| 枚举 glue 与 match lowering 重复实现 | P1 | tag/offset 错 → 静默析构错地址 | 复用 `enum_lowering`/`enum_variant_payload_ptr`；IR golden 锁「switch + 每 variant 一次调用」 |
| 实例漏收（known_types 不完备） | P1 | 有析构类型不析构（静默漏） | `check_drop_glue_signatures` 已有「destructor should be collected」错误兜底；M6a 补「只写不用」的测试；M6b 靠 `.qi` 补跨包实例 |
| `.qi` 版本不兼容 | P1 | 旧依赖产物不重建 → 漏桥/错布局 | `.qi` 版本 bump + 构建时强制重建依赖（M6b） |
| G7b 无条件旧值析构与「部分初始化」冲突 | P2 | 未初始化字段/元素被析构 | 语法层已要求聚合全初始化；数组/字段访问前必须已赋值；补 typeck 测试 |
| 与 P2/`String` 的顺序 | P2 | 先做 enum glue，`Option[String]` 若被 stdlib 手工 free + 将来 Drop 双释 | M6a 只对单包 + P2 前类型；M6c 等 P2 |
| 性能（glue 内联膨胀） | P3 | 每个 drop 点一段 tag switch | M6a 只求正确；M6c 抽共享 glue 函数 |
| 与 `defer` 顺序的交互 | P3 | 枚举 glue 放在清理块里改变 defer 顺序 | 只在 scope-exit 清理块末尾按既有顺序插入；01/07 golden |

**暂缓（明确不做）**：panic unwind 析构、临时值析构（08）、`mem::forget`/`ManuallyDrop`、per-field drop flag、`impl Drop for String`（P2 前）、带 where 约束的 Drop impl、union/位域析构、跨包枚举 variant-aware flags。

## 十、验收清单（可直接执行）

1. `cargo test -p ql-typeck -p ql-mir -p ql-codegen-llvm -p ql-borrowck`；
2. `cargo test -p ql-cli`（codegen golden、project/interface、跨包）；
3. 重跑 62 探针矩阵：`python target/m6design/run_probes2.py`（脚本已参数化 QL 路径与 RESULTS 目录），逐项对照 §1.3 与 §4.6；
4. `ql build stdlib`（或仓库既有 stdlib 构建入口）+ stdlib 冒烟（M6c）；
5. 新增探针最少集：泛型实例×2、枚举 glue×3、枚举 own Drop×2、跨包三级链×1、字段/数组重赋值×2（已有 g7b）。

## 附录 A：证据索引

- 探针源码：`target/m6design/probes/single/`（44）、`projects/`（11）、`adhoc/`（7，含 g7b 两个与 54c/d/e、alias、enum_own_drop_param）；
- 原始输出：`target/m6design/results2/raw/<name>_<tag>.txt`（`sync/check_dep/check_app/run_app/check/run/mir`）；
- 矩阵汇总：`target/m6design/results2/matrix.json`（旧基线 `results/` 保留对照，diff 仅 06：2→102）；
- IR 证据：`target/m6design/probes/.../out.ll`（枚举构造无 drop flag：`21/out.ll`；泛型函数实例有 drop flag：`17/out.ll`；泛型方法实例无：`18/out.ll`）；
- 关键诊断原文：`results2/raw/10_generic_impl_drop_reject_check.txt`、`30c_enum_own_drop_binding_check.txt`、`54_xp_generic_payload_run_app.txt`、`56b_xp_duplicate_forwarder_check_app.txt`。

## 附录 B：与既有文档的差异（需同步修订）

1. `destructors.md` §八：G17「析构函数体可搬字段」的例外在 M6a 收回（探针 38 证明双重释放）；补充「析构体只读字段」规则与诊断。
2. `destructors.md` §九：M6 的验收信号更新为本文 §4.6。
3. `ergonomics-mechanisms.md` §六：工作量 5–8 周从「XL 估算」细化为本文 29–41 人日；「MIR drop glue 表」的描述订正为「per-local CleanupKind + codegen 按类型渲染」（`module.rs:111/245` 不存在独立 glue 表）。
4. `ownership.md`：补 G7b（字段/元素重赋值旧值泄漏）与探针结果；G7 行标注「已落地 f6ad76b6」。
