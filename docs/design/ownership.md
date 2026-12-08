# 所有权与值语义

## 目标

结论：语言的能力要从语言机制来，不要从库的约定来 —— 所有权不是一条编码规范，是编译器的判断依据。

三条硬要求：

1. **每个值有唯一的所有者**，所有者是绑定（或临时值），不是一个约定俗成的注释
2. **复制与移动由类型决定，不由调用点决定**：调用点不写 `move`、不写 `clone`、不写 `close`
3. **违反所有权的程序在编译期被拒** —— 不是"文档说不能这么写"

这份文档是 `docs/design/destructors.md` 缺的那块地基。那份文档第八节写下了一条所有权规则（"`impl Drop` 的类型在复制点静默变移动"），但设计语料里没有任何一份文件解释这条规则的来处、边界和它不覆盖的地方。本文补上：**先定义"值是什么"（第一节）、"有几种所有权模式"（第二节）、"移动检查到底检查什么"（第三节）、"借用为什么不在里面"（第四节），然后把 Drop 作为所有权的一个消费者接回去（第五节），最后才是库和未决问题（第六、七节）。**

判断标准：本文里每一条"今天如何"都必须能被复现，路径与日期写在括号里（二进制 `target/lead3/debug/ql.exe`，`ql 0.1.0`，SHA-256 `14CE373DBEC210BC034E04F33C55EF659E81A521B2E496C9514121EBE6E0878D`，构建于 2026-12-01 04:17；实测于 2026-12-01）。每一条"将来如何"必须写清改哪个 crate 的哪个函数。凡是今天没有模型的地方，直接写"没有模型"并给建议，不用"原则上"糊过去。

**观察的边界（先说清楚，后文才能被正确引用）**：带 `impl Drop` 的程序今天**能跑到运行期**——`crates/ql-codegen-llvm/src/renderer.rs:162` 的 `RegisterCleanup { .. }` 走 `CleanupKind::Drop` → `render_drop_glue`（`:185`），全文件 0 个 `unimplemented!`（2026-12-02 复核）。所以下面对 droppable 程序的"今天"既有 `ql check` 的诊断与 `ql mir` 的 MIR 形状，也有 `ql run` 的退出码（`ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql` exit 42）。本文里"一旦 drop glue 接上"这个前缀**已按 2026-12-02 的实现去掉**：§3.4 与 §5 的推论可以直接读成"今天的事实 + 仍未修的缺口"。

## 一、值是什么

结论：**这个语言里的值是纯位模式（byte copy），复制就是复制这些位，没有副作用、没有回调、没有"深拷贝"**。

这一条不是"今天将就"，它是全部其它结论的前提。一个值占据一块存储，`let b = a` 之后 `a` 和 `b` 是两块独立的存储，内容相同，互为镜像而不是互为目标。这解释了今天所有不报错的复制：

| 复制点 | 行为 | 证据（实测于 2026-12-01） |
| --- | --- | --- |
| `let b = a`（struct） | 位复制，`a` 之后仍可用 | `target/own-doc/p3_use_after_bind_struct.ql`：ok |
| `let b = a`（`String`） | 位复制，两个 `String` 指向同一块堆内存 | `target/own-doc/p9_string_copy.ql`：ok |
| 传参 `consume(a); consume(a)` | 每次传参复制一份 | `target/own-doc/p1_copy_at_call.ql`：结构体含 `*mut U8`，两次传参 + 两次绑定全部 ok |
| 传参后再用原值 | 原值未受影响 | `target/own-doc/p6_arg_then_use.ql`：exit=4 |
| 循环里传参 | 每轮复制一份 | `target/own-doc/p5_loop_copy.ql`：三轮回合 exit=3 |
| 字段读 `let i = o.inner` | 复制字段，`o` 整体仍可用 | `target/own-doc/p2_move_field.ql`：exit=12 |
| `self` 接收者 | 复制一份，方法内的修改不回到调用方 | `target/own-doc/p51_self_method_mutation.ql`：两次调用各 42，exit=84 |

**"复制 = 位复制"的代价在哪里**：一个 `*mut U8` 字段被复制，是**两个值指向同一个堆对象**。这不是缺陷，而是今天整个标准库共享堆内存的机制：`String` 就是这么实现的（`let a = "x"; let b = a` 之后两者共用一个缓冲）。`std.io` 的 `File` 曾经是另一个例子——它包着可复制的 `FileHandle`，而 `FileHandle` 就是一个 `*mut U8` 的 `record` 字段（2026-12-02 实测）；2026-12-05 收成一个类型之后**不再成立**：`pub struct File { record: *mut U8 }`（`stdlib/packages/io/src/lib.ql:137-139`）带 `impl Drop`，`let second: File = first` 是移动而不是复制，再用 `first` 报 ``local `first` was used after move``（实测于 2026-12-05，探针 `target/docsio/probe/copy`）。所以今天"两个值指向同一个堆对象"的活例子只剩 `String`（以及第四节那种裸指针别名）。位复制是把"谁拥有那块堆"这个问题**推迟**了，而不是回答了它。

所以第一节的一句话定义要写在这里：**"复制"在本文里始终指位复制，且本文只讨论"复制是否还能发生" —— 复制出来的两个值是否都还被允许被析构。** 复制本身没有语义，析构才把复制变成问题。

一个已经量过的边界：地址可以被复制，也可以越过 `unsafe` 被写穿——`target/own-doc/p50_raw_alias.ql`（`var v = 1; let p: *mut Int = unsafe { &v }; unsafe { *p = 9 }`）check ok、exit=9，说明 `&x` 是真正的别名，改动对 `v` 可见。这是第四节唯一能用的"共享"手段，也是今天唯一能造成"两个值看见同一个对象"的语法。

## 二、三种模式

结论：这个语言**只有三种所有权模式，且"不可复制"只由 `Drop` 触发** —— 也就是 **affine-on-drop-only**（仿射性只在带析构的类型上生效），不是全局仿射。

| 模式 | 触发条件 | 调用点写法 | 今天的实现 |
| --- | --- | --- | --- |
| **位复制** | 类型的 `impl Drop` 不存在 | 什么都不写，值照常用于 | 已实现（`p1`、`p9`、`p51`） |
| **静默移动** | 类型的 `impl Drop` 存在 | 什么都不写，复制点变成移动点，再用报 `used after move` | **已实现**（2026-12-02 复核）：读一个 `impl Drop` 类型的值按值即移动，再用报 ``local `a` was used after move``（探针 `g1`：`let b = a` 之后 `let c = a` 报错，note 是 ``consumed here because the type has a `Drop` implementation and is not copyable``） |
| **显式 `move`** | 只有 `move` 闭包捕获一处 | `move (x) => ...` | 捕获语义已实现（`p18` 报 used-after-move）；**闭包本身今天不可 codegen**（`p16`/`p17`） |

### 2.1 决定：不引入 `Clone`，不引入 `!Copy`

这是全篇最需要写死的一条。三个候选比较过（`docs/design/destructors.md` 第八节已记录选择），本文从所有权一侧再确认一次：

| 候选 | 调用点 | 为什么否 |
| --- | --- | --- |
| `Clone` trait，复制处写 `.clone()` | 每个复制处加一次方法调用 | 违反"调用点无仪式"；而且今天**连 `Clone` 这个名字都解析不到**：`target/own-doc/p63_clone_impl_rejected.ql` 报 ``unresolved type `Clone` ``，`target/own-doc/p64_clone_call.ql` 报 ``unknown member `clone` on type `File` ``。要走这条路得新造一个 trait + 一套方法查找 + 显式 opt-in |
| `!Copy` opt-in 标记（Rust 的 `Copy` 反过来写） | 类型定义处加标记 | 标记是**可选**的，而析构是**必然**的：用户可以不写 `!Copy` 而写 `impl Drop`，二者矛盾，编译器仍然要在复制点替你决定。既然决定权在编译器，标记就是纯噪音 |
| **`impl Drop for X` 自动让 `X` 在复制点变移动** | 复制点静默变移动，错误在编译期 | 选这条：`Drop` 已经是必需的声明，复用它不新增任何语法面 |

因此**"有析构但可复制"这个组合在语言里不存在**：它不是让用户自己负责，而是由编译器在复制点报错。这一条必须写进契约，因为它是"同一个堆块被 free 两次"的唯一预防手段 —— `docs/design/stdlib-api.md` 的 §3.1 后果 1 已经把这个风险点名（"值语义会让 `File` 被复制…同一句柄被 fclose 两次是未定义行为"）。

### 2.2 决定：没有"部分移动"的显式语法，也没有 `move` 表达式

今天 `move` 这个关键字**只有闭包捕获一个落点**：`crates/ql-parser/src/parser/expr.rs:276-319` 的 `parse_closure` 是唯一 `eat(TokenKind::MoveKw)` 的地方，紧跟 `expect(LParen)` + `expect(FatArrow)`。所以：

- `let b = move a` **不可解析**：`target/own-doc/p46_explicit_move_expr.ql` 报 ``expected `(` to start closure parameters``
- `Session { file: move f, id: 1 }` **不可解析**：`target/own-doc/p61_no_move_on_field_init.ql` 同一条诊断

结论：**移动是被推导的，不是被写的。** 语言的表面不给用户"我在这里搬一次"的语法，因为那会让移动成为调用点的责任（第一条硬要求的反面）。将来要加"显式搬一个部分"，得先回答"为什么推导不够"，今天没有这个理由。

M6b2 之后，"部分移动"仍然**没有语法**，但不再一律是错误：从一个没有自有 `Drop`、字段析构链可拆的 struct/tuple/定长数组上搬走一个带析构的字段或元素，会被推导成一次**按叶子跟踪的移动**（`crates/ql-typeck/src/drop_impl.rs` 的 `owning_leaf_paths`；MIR 侧 `PartialDrop` + `CleanupKind::DropPart`）。搬走只清该叶子的 flag，容器出口只析构仍在位的叶子；随后覆盖该位置会重新置位并对旧值析构。自有 `Drop` 的类型、枚举 payload、动态下标、`move self` 接收者仍是整值移动或拒绝。设计细节与实测见 [`destructor-mechanism`](/design/destructor-mechanism) §4.8。

### 2.3 模式判定只有一个输入：`impl Drop` 是否存在

实现侧看得很清楚：`crates/ql-typeck/src/drop_impl.rs:20-24` 定义了编译器已知的两个名字（`DROP_TRAIT_NAME = "Drop"`、`DROP_METHOD_NAME = "drop"`），`:44-45` 的 `collect_owning_items` 把 `targets` 的 `ItemId` 收进 `owning_items`，`contains_ty`（`:81-83`）今天直接委托递归的 `needs_drop`（`:90`）——旧版这里只看 `ItemId` 是否在表里：

```rust
pub fn contains_ty(&self, ty: &Ty) -> bool {
    matches!(ty, Ty::Item { item_id, .. } if self.targets.contains_key(item_id))
}
```

这就是"模式判定只有一个输入"的字面实现，同时也是**G8/G9 的根因**（`contains_ty` 不考虑字段，见 §3.4）："有析构"不是类型的结构性质，而是类型声明处的一条记录。

用户自己声明 `trait Drop` 今天被硬拒：`target/own-doc/p73_trait_drop_decl.ql` 报 `` `Drop` is a compiler-known trait and cannot be declared ``（标签 "this declaration redefines a compiler-known trait"）；`impl Drop for String` 另有专门诊断（`target/own-doc/p35_drop_for_string.ql`）。所以模式判定不会被用户伪造 —— 名字在 `crates/ql-typeck/src/drop_impl.rs:221-238` 的 `check_trait_declarations` 一处固定（报错在 `:228`），用户只能通过 `impl` 声明"这个类型有析构"，不能声明"什么是析构"。

## 三、移动检查

结论：今天检查的是**"一个绑定的移动状态机"**，不是"值的生命周期"。它覆盖两条路径（`move self` 方法接收者、`move` 闭包捕获），**不覆盖**复制点、传参、字段初始化、返回、重新赋值 —— 而这些恰好是 `impl Drop` 落地后最危险的地方。

### 3.1 今天检查什么

`principles.md:31` 的说法是"移动后使用检查已落地，覆盖 `move self` 与 `move` 闭包捕获"。逐条复现，这个说法准确，而且**边界也和它暗示的一样窄**：

| 情形 | 诊断 | 证据（实测于 2026-12-01） |
| --- | --- | --- |
| `move self` 方法调两次 | ``local `f` was used after move`` + 次标签 ``consumed here by `move self` method `close` `` | `target/own-doc/p12_move_self_double.ql`、`p34_drop_move_self_then_use.ql` |
| `move self` 之后读字段 | 同上 | `target/own-doc/p13_move_self_then_field.ql` |
| 循环体内 `move self` | ``local `t` may have been moved on another control-flow path`` | `target/own-doc/p31_move_self_in_loop.ql`，附加注"only known to be moved on some incoming paths" |
| `move` 闭包捕获 `String` 后使用 | ``local `s` was used after move`` + ``captured here by `move` closure`` | `target/own-doc/p18_closure_move_string.ql` |
| `move` 闭包捕获 struct 后使用 | 同上 | `target/own-doc/p16b_closure_move_use_h_after.ql` |

诊断的两条措辞与确定性分级在 `crates/ql-borrowck/src/analyze.rs:1309-1366`（`check_moved_use`）（`MoveCertainty::Definite` → "was used after move"，`MoveCertainty::Maybe` → "may have been moved on another control-flow path"），去重靠 `DiagnosticKey { local, use_span, certainty, origin_spans }`。`MoveReason` 枚举在 `crates/ql-borrowck/src/moves.rs:44-55`，今天**七个**变体：`MoveSelfMethod`、`MoveClosureCapture`、`AwaitTaskHandle`、`SpawnTaskHandle`、`CallTaskHandleArgument`、`ReturnTaskHandle`、**`MoveDroppableValue`**（`:52-54`，表示"复制点因为类型有 Drop 而变成移动"；2026-12-02 复核）。

### 3.2 一个重要的实现事实：移动不写进 MIR

`ql mir` 里**看不到移动**。对 `target/lead/probe/drop/mv1.ql`（一次 `t.take()`），MIR 是普通的 `assign l3(_t1) = take(l2(t))` 加作用域出口的 `storage_dead l2`，没有标记、没有空值化。移动完全是 `ql-borrowck` 的分析结果，`ql-mir` 不知道这件事。

这条的后果要说清：**加"复制点变移动"的检查，工作量在 borrowck，而"复制点的析构标志要清掉"的工作量在 MIR lowering，两者是两个 crate、两个独立缺陷**（见 §3.4 和 §5.3）。把它们当成一件事做，会得到"有诊断但运行期仍然双析构"的产物。

### 3.3 复制点今天的实测：零诊断

| 程序 | 结果 | 证据（实测于 2026-12-01） |
| --- | --- | --- |
| `let b = a; let c = a;`（droppable `File`） | check ok | `target/own-doc/p22_drop_type_let_copy.ql` |
| `consume(f); consume(f)`（droppable `File` 传参两次） | check ok | `target/own-doc/p21_drop_type_twice.ql` |
| `let i = o.inner`（从 droppable `Outer` 搬字段） | check ok | `target/own-doc/p37_drop_field_move.ql` |
| `let x = p.a`（从 droppable 类型里搬一个 droppable 字段） | check ok | `target/own-doc/p65_partial_move.ql` |
| `Session { file: f, id: 1 }`（把 droppable 值塞进结构体字段） | check ok | `target/own-doc/p53_droppable_into_field.ql` |
| `let g = f`（先把 f 搬进字段，再绑定一次） | check ok | `target/own-doc/p58_use_after_move_into_field.ql` |
| `f.close()`（`move self` 方法） | check ok | `target/own-doc/p33_drop_move_self.ql` |
| `var f = make(); f = make()` | check ok | `target/own-doc/p27_drop_reassign.ql` |
| `return inner`（返回一个 droppable 局部） | check ok | `target/own-doc/p28_drop_return_local.ql` |

九条全 ok。**这就是 `destructors.md` 第八节的规则今天的状态：规则写下来了，检查一条都没有。**

（2026-12-06 复核：上表 116/117 两行已经过时——从 droppable 容器里搬字段、搬元组槽位或数组元素现在是诊断而不是 ok，见 §3.4 的 G12/G14 与后面的 G17 条；本条表格保留的是 2026-12-01 的历史实测。）

### 3.4 已经接受但错的程序（soundness gaps）

每个 gap 给两件事：它今天在 MIR 里是什么形状，以及**它今天到底还错不错**。（2026-12-02 复核后，本表大多数行已从"接上 drop glue 就 P0"变成"已修"或"直接报错"；2026-12-07 复核后 G7 的重新赋值泄漏也已修，仍开着的是 `var self` 的借用语义缺口（见 G15 末段）；G6、G10–G13 已在 2026-12-02 前后收口，G14–G17 见下文各段。）分级口径：P0 = 运行期一块内存被释放两次或读到已释放内存；P1 = 泄漏（不毁内存，但"确定性释放"这条契约不成立）；P2 = 语义意外但今天无害。

| # | 程序 | 今天 check | 今天会发生什么 | 级别 |
| --- | --- | --- | --- | --- |
| G1 | `let b = a; let c = a`，`a` 是 droppable | **今天直接报错**：`local `a` was used after move`（探针 `g1`，2026-12-02） | 复制点已是移动点，不再有三个绑定 | 已修 |
| G2 | droppable 值传参两次（`p21`） | **今天直接报错**：第二次传参报 ``local `a` was used after move``（2026-12-02 实测） | **参数今天会析构**：被调函数的 MIR 有 `$drop_flag(v)` 与 `c0 drop l1 @ s0`（`crates/ql-mir/src/lower.rs:2732 register_param_drop`、`:2811 emit_scope_drops`），调用方在实参处清标志（`assign $drop_flag(a) = false`），不再是"一个值当两个用" | 已修 |
| G3 | 返回 droppable 局部（`p28`） | ok | **已修**：`return r` 在 `assign $return = r` 之后清 `$drop_flag(r)`（`crates/ql-mir/src/lower.rs:1139` 的调用、`:2589` 的 `emit_move_clears` 定义；2026-12-02 探针 `g3` 的 MIR 里可见 `assign $drop_flag(r) = false`），作用域出口不再析构刚返回的值 | 已修 |
| G4 | `move self` 方法（`p33`） | ok | **已修**：接收者按参数路径登记析构（被调函数 MIR 有 `$drop_flag(self)` 与 `c0 drop l1 @ s0`，`crates/ql-mir/src/lower.rs:2732`），调用方在接收者降成实参后清标志（`assign $drop_flag(r) = false`，探针 `g4`） | 已修 |
| G5 | `Session { file: f, .. }`（`p53`） | **今天报错**：字段初始化后再用 `f` 报 ``local `r` was used after move``（探针 `g5`） | 字段初始化已是移动点，不再"`Session` 一份、`f` 又一份" | 已修 |
| G6 | 条件分支里 `move self`（`p66`：`if n == 1 { r = f.close() } else { r = 2 }`） | ok | **已修**：`close(f)` 之后调用方会清标志——探针 `g6` 的 MIR 里 then 分支（`bb3`）有 `assign $drop_flag(f) = false`，汇合点 `bb2` 再 `branch $drop_flag(f)`，所以走过 then 分支的路径不会在出口二次析构 | 已修 |
| G7 | 重新赋值 `var f = ...; f = ...`（`p27`） | ok | **已修（2026-12-07）**：赋值点在 store 之前先按 `$drop_flag` 补一次条件 `run_cleanup` 析构旧值，store 新值之后再置标志 `true`，所以旧值与新值各析构一次、不再泄漏。实现：`emit_reassignment_old_value_drop`（`crates/ql-mir/src/lower.rs:3696`；两处 Assign 降级调用点 `:2122` 与 `:2281`）先跑 RHS 的移动清标志（`emit_move_clears`，`:3506`），再由 `drop_cleanup`（`:3714`）找到该 place 已登记的析构 cleanup、交给 `emit_drop_flag_check`（`:3753`）。自赋值 `f = f` 与 `f = pass(f)` 在检查前标志已是 `false`，检查成为空操作，不会二次析构。**分工**：修复点只在 MIR lowering，借用检查不介入重新赋值的旧值析构；借用检查侧也不存在「栈聚合值部分读/借用后再整值搬移」这个缺口——先读聚合的 Copy 字段、再把整个聚合搬走是合法形状（整值只析构一次），不拒绝。证据：`crates/ql-mir/tests/drop_lowering.rs` 的六个重赋值用例、`fixtures/codegen/pass/reassign_drop_old_value.ql` + `tests/codegen/pass/reassign_drop_old_value.ll`、`ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`（运行期析构计数全部对上才返回 42） | 已修 |
| G7b | 字段/数组元素重赋值 `slot.leaf = ...` / `arr[i] = ...` | ok（无诊断）；主路径已实现 | **已修（2026-12-08，g7b `9eb9d2e9`）**：G7 的整变量路径之外，带 projection 的目标在 store 前由 `emit_projected_place_old_value_drop` 发 `RunCleanup(DropPlace)` 析构旧值（base 即有）；残留缺陷是 per-leaf 跟踪容器 + **运行期下标**（`items[i] = v`）无法静态命名 leaf 时旧代码落到无条件 `DropPlace`，命中早先 move 出的洞会**重复析构**。修复：per-leaf 分支只在 `static_path_of_place` 有值（`s.leaf`/`t[0]`/`a[3]`）时发 `DropPart`，运行期下标不发（宁可漏一次被覆盖旧值，绝不双析构）；写入的新值仍由作用域出口 per-leaf flag 析构。遗留（有意取舍）：运行期下标覆盖「已 move 出的洞」时旧值可能泄漏；`*ptr = v` 不走本路径。回归：`crates/ql-mir/tests/drop_lowering.rs` 4 例（字段/元组/数组元素/运行期下标不双析构）、`fixtures/codegen/pass/projection_reassign_drops_old_value.ql`+`.ll`、`ramdon_tests/executable_examples/187_sync_projection_reassign_drops_old_value.ql`（exit 42） | 已修（含 1 条有意泄漏取舍） |
| G8 | struct 含 droppable 字段（`p43`） | ok | **已修**：父类型递归析构字段——`needs_drop` 按字段递归（`crates/ql-typeck/src/drop_impl.rs:55-57`、`:90`），codegen 逐字段 `render_field_drops`（`crates/ql-codegen-llvm/src/renderer.rs:203`）；2026-12-02 探针 `g8` 的 MIR 里 `Holder` 局部有 `drops=[c0]` | 已修 |
| G9 | `[File; 2]` 局部（`p45`） | ok | **已修**：数组元素按下标逐个析构（`tests/codegen/pass/drop_glue_array.ll:8` 的 `@ql_drop_glue_array_2_drop`，每个元素一次 `getelementptr`；探针 `g9` 的 MIR 里 `[Res; 2]` 局部有 `drops=[c0]`） | 已修 |
| G10 | `&f` 取一个 droppable 局部的地址，指针逃出作用域（`p60`） | **今天直接报错**：`cannot take the address of a value of type `Res` because it has a destructor`（note："this pointer can outlive the value, which is destroyed when its scope exits"，探针 `g10`，2026-12-02） | 取不到地址就不存在悬垂 | 已修（用拒绝的方式） |
| G11 | droppable 值放进字段后原绑定被重新读取（`p58`） | **今天直接报错**：赋值后再读原绑定报 ``local `f` was used after move``（探针 `g11`） | 写入即消费，原绑定不可再读 | 已修 |
| G12 | 从 droppable 类型搬字段（`p37`） | **今天直接报错**：`cannot move out of field `inner` of `b` because type `Boxed` implements `Drop`（note "this move leaves a hole in a value its destructor still expects to be whole"，探针 `g12`） | `destructors.md` 第四节"第一版禁止从 `Drop` 类型的字段搬出"**已经是实现事实** | 已修 |
| G13 | `impl Drop for Holder[Int]` + `fn make() -> Holder[Int]` | ok（`p69`，但结构体字面量必须写 `Holder { value: 1 }`，写 `Holder[Int] { value: 1 }` 是解析错误） | 具体实例化的 `Drop` 照常登记（`c0 drop l2 @ s0`、`$drop_flag(h)`），返回路径已在 `crates/ql-mir/src/lower.rs:1139` 清标志 → 继承的 G1/G3 分支已随它们一起修掉；`Holder[Int] { .. }` 字面量语法不通仍是独立的小缺口 | 仅剩字面量语法 |
| G14 | 从“外层没有 `Drop`、但字段（或数组元素、元组槽位）有”的容器里把那个字段搬出（`take(boxed.inner)`、`return boxed.inner`、`[boxed.inner, ..]`、`take(arr[0])`） | **今天直接报错**：`cannot move out of field `inner` of `boxed` because type `Holder` owns a value of type `Inner`, which has a destructor`（2026-12-05 实测，`target/gendrop-audit/probe/p5e_field_move_double_drop` 从 run 207 变 check exit 1） | `reject_field_move_out_of_a_drop_type`（`crates/ql-borrowck/src/analyze.rs:842`）已将守卫从“外层类型 Drop”改成“`needs_drop(移动的字段类型)` 且 `contains_ty(外层类型)`”的对，此前只在 `BindPattern` 一处调用、所以呼叫参数/返回/聚合文字量都漏过；现在改在 `read_or_consume_operand`（所有按值操作数的入口）里判定 | 已修 |
| G16 | 只给某个实例化写了 `impl Drop for Holder[Int]`，却把它当成 `Holder[U8]`/`Holder[Bool]` 的析构函数 | **已修**：只对被声明的那个类型生效，别的实例化没有析构函数（`p19_partial_inst_scope` 从 run 200（LIVE=2）变 run 0（LIVE=0）、`p7b_inst_size_mismatch` 从 run 101 变 run 1） | `DropImpls` 的 `targets` 键从 `ItemId` 改成 `(ItemId, Vec<Ty>)`，`method(ty)` 逐字匹配类型实参（`crates/ql-typeck/src/drop_impl.rs`）；重复实现的判定同样按（item, 实参）而不是按 item，所以两个实例化可以各写一个析构函数。codegen 侧由 `SignatureTable::destructor_for` 严格按"接收者类型 == 被销毁类型"选，找不到就不发调用（`b6c04226`）。注意 `owning_items`（"靠字段拥有东西"）仍是声明级属性、对每个实例化成立，只有 `impl Drop` 是"某个类型"的属性 | 已修 |
| G15 | 有析构（含只靠字段析构）的类型上声明按值 `self` 接收者的方法（`pub fn wrap(self)`、`pub fn peek(self)`） | **今天直接报错**：``Owner` owns a value with a destructor, so the value is not copyable, and `wrap` takes it by value: a `self` receiver copies the owner, so the copy is destroyed while the caller still destroys the original`（2026-12-05 实测，`F:\qlang\target\lead13\p40\main.ql` 从 run 42 变 check exit 1） | 按值 `self` 是位拷贝：被调方拿到一份拷贝，转发给 `move self` 方法或返回时那份拷贝被析构，调用方自己的原值在作用域出口再析构一次。`check_owning_receivers`（`crates/ql-typeck/src/drop_impl.rs`）在声明点按 `needs_drop(self 类型)` 判定，只有裸 `self` 被拒；`move self`（移动）、`var self`/`&mut self`（原地写借用）、`&self`（只读借用，调用点不要求可写 place）都放行。`std.out` 的 `Line::len` 由此改成 `&self`（它只读 `record`，写成 `var self` 会让 `let line: Line = ...` 调不了，等于把只读方法错标成可变）；其余 stdlib 方法本来就是 `move self`/`var self`/`&self`。**2026-12-07 收口**：`var self` 再转发给 `move self` 方法仍会二次析构（`probe-self/var_self.ql` run 43 = 2 次）这个独立缺口已由 borrowck 堵上——`var self`/`&self`/`&mut self` 方法体里把接收者整值搬出现在直接报错（见 §3.4 末的「G15 收口」段） | 已修 |
| G18 | 从借用接收者（`&self`/`&mut self`/`var self`/裸 `self`）身上搬出一个可析构的**部分**（字段、元组槽位、定长数组元素；含 `let x = self.field` 与 `for item in self.items` 的投影） | **今天直接报错**：`cannot move out of field `inner` of `self` in a `var self` method because the receiver is an in-place borrow of the caller's value, which the caller still owns and destroys`（2026-12-08 新增；此前由 M6b2 析构洞规则用「容器析构器」措辞碰巧挡住，理由不对，且含 `Deref` 的路径整条放行） | 在唯一的字段搬出守卫 `reject_field_move_out_of_a_drop_type` 内、per-leaf 放行之前判「基座 == 借用接收者 且 `needs_drop(移动部分)`」；措辞表与去重集与 G15 共用（`borrowed_receiver_wording` / `Reporter::borrowed_receiver_moves`），`move self` 保持原措辞、空 path 整值仍归 G15 | 已修 |

三条结构性观察比单条 gap 更重要：

1. **G1–G6 的六个面已按 2026-12-02 的实现修掉**：`crates/ql-mir/src/lower.rs` 的 `emit_move_clears`（定义 `:3506`）有七处调用——`:1362`（return）、`:2236`（RepeatArray）、`:2552`（`?` 的 error_local）、`:2583`（`return` 里 `$return` 赋值之后）、`:3022`（调用实参）、`:3219`（聚合字面量）、`:3502`（BindPattern），实测于 2026-12-02。G7 的缺口已在 2026-12-07 用同一个赋值点的 `emit_reassignment_old_value_drop`（定义 `:3696`）补上：它先按已有的析构 cleanup 条件析构旧值，`emit_reassignment_drop_flag`（定义 `:3677`）只在 store 之后重置标志。
2. **G8/G9 的根因那一行已修**：`crates/ql-typeck/src/drop_impl.rs:90` 的 `needs_drop` 现在**按字段递归**（`:55-57` 逐字段调用），不再是 `contains_ty` 的 `ItemId` 精确匹配；所以"是否有析构"重新是类型的结构性质，"拥有资源的类型"可以组合（§6 规则 2 依赖它）。2026-12-02 探针 `g8`/`g9` 的 MIR 里 struct 局部与数组局部都有 `drops=[c0]`。
3. **G10 是第四节的结论**：没有借用模型时，`&x` 是一个可以随便逃走的裸地址，而移动检查只跟踪"绑定的移动状态"，完全不介入裸指针的可见性。

**G17（2026-12-06 收口）：只许整值移动的最后两个形状。** G12/G14 之后还剩两处 check 会放过「搬零件」：枚举 payload 按值绑定（`match slot { Slot.Full(buffer) => ... }`，修复前 check ok，运行期析构 **0 次**——泄漏，P1）与「外层实现 `Drop`、字段类型是 `String`/`Bytes`」的字段搬出（`struct Frame { text: String }` + `fn take_text(move self) -> String { return self.text }`，修复前 check ok，被调方法先析构 `self.text`、调用方再释放返回的拷贝，同一缓冲区双 free，P0）。今天两者都直接报错：`cannot move a payload out of an enum value because the payload is a value of type `X`, which has a destructor` / `cannot move out of field `text` of `self` because type `Frame` implements `Drop`（2026-12-06 实测，`F:\qlang\target\movecheck\probes\matrix\e3rt`、`s1_string_field` 从 check exit 0 变 exit 1）。修复在 `crates/ql-borrowck/src/analyze.rs`：新增 `reject_enum_payload_move`（在 `BindPattern` 处按 `pattern_ty` + `droppable_pattern_binding_ty` 判定），`reject_field_move_out_of_a_drop_type` 用 `is_copyable_part` 把 `String`/`Bytes` 也算作不可复制（`needs_drop` 对它们为 false，旧守卫因此漏过）、元组槽位措辞改成 `tuple slot N`、并显式放行 `fn drop(move self)` 体内的字段搬出（这是析构函数的本职，stdlib 的 `free_string(self.text)` 依赖它）。规则与证据见 `destructors.md` 第八节「带析构类型只能整值移动」。

**G15 收口（2026-12-07）：借用接收者不得把 `self` 整值搬出。**

`&self`、`&mut self`、`var self` 三种接收者都是**调用方那个值的借用**：`&self` 只读、`&mut self`/`var self` 原地写，三种都不在调用点搬走值，所以 `check_owning_receivers`（`crates/ql-typeck/src/drop_impl.rs`）只拒绝裸 `self` 的声明点检查是对的，不应把三种借用接收者也一起拒掉（拒掉会把只读方法错标成可变，`Line::len` 就是这么从 `var self` 退回 `&self` 的）。问题在**方法体里怎么用 `self`**：把它转发给 `move self` 方法、按值传给别的函数、或者 `return self`，等于从调用方仍然拥有、并会在作用域出口析构的那个值里再复制/搬出第二份所有权——callee（或调用点）析构一次、调用方再析构一次，同一块资源双析构（P0）。这是"读"上的判定、依赖移动状态机，所以落点在 borrowck 而不是 typeck。

实现：`crates/ql-borrowck/src/analyze.rs` 新增 `reject_move_of_a_borrowed_receiver`，在**唯一的移动收口点** `apply_consume` 里调用，因此 `read_or_consume_operand`（显式按值传参/聚合元素/`return`）与 `classify_move_receiver_operand` 的 `pending_consume`（`self.take()` 这类方法值转发）两条路径都被覆盖；`borrowed_receiver_kind` 从当前函数接收者参数取 kind，`Shared`/`Exclusive`/`Mutable` 命中、`Move` 放行。诊断措辞与既有 Drop 移动诊断同构（`cannot move out of `self` in a `&self` method because the receiver is a borrowed reference of the caller's value, which the caller still owns and destroys`，标签 `the caller owns the original, so the value would be destroyed here and again by the caller`；`var self` 用 `in-place borrow`、`&mut self` 用 `mutably borrowed reference`）。同一次搬移在 MIR 里会经过多条分析路径，`Reporter` 按 `(local, span)` 去重，所以一个转发点只报一条。

不误伤的合法形状（回归：`crates/ql-borrowck/tests/drop_semantics.rs` 的 6 条新单测、`tests/ui/drop_move_self_forwarded_from_var_self.stderr` 与 `tests/ui/drop_move_self_returned_from_shared_receiver.stderr` 两条 UI 负例、`ramdon_tests/executable_examples/119_sync_borrow_receiver_whole_value_move.ql` 的运行期析构计数）：读 `self` 的 Copy 字段或子投影、`for item in self.items`、`&self` 转发 `&self` 方法、`var self` 转发 `var self` 方法并原地改字段、`move self` 接收者的所有整值移动（绑定、传参、方法转发）；"先读聚合的 Copy 字段、再整值移动聚合"仍然合法（整值只被析构一次，读走的 Copy 字段没有析构器），所以本次收口不碰这类形状。

两条已知限制，写在文档里以免下次误判：(1) **调用点不诊断**——借用检查只看当前方法体，`var f = owner; f.forward()` 这种包一层绑定的调用不会在调用点被拦，被拦的是"方法体里搬走借用接收者"；(2) 判定用 `contains_ty`（即 `needs_drop` 的递归版），所以**拥有 `String`/`Bytes` 却没声明 `impl Drop` 的类型**（如 `struct Text { body: String }`）从借用接收者整值搬出仍不报错——那是 `String` 所有权未被 drop 表建模的独立缺口（G17 只在"外层有 `Drop` 的字段搬出"这条路上把 `String`/`Bytes` 算作不可复制），不在本次范围。

**G18 收口（2026-12-08）：借用接收者不得把 `self` 的一部分搬出。**

G15 只管**整值**搬出（空 path：转发 `move self` 方法、按值传参、`return self`）。同样的「借用不转移所有权」还落在**部分**上：`fn unwrap(var self) -> Int { let taken: Inner = self.inner; ... }`、`&self` 方法里 `for item in self.items` 把投影成元组/数组的值当移动——调用点没有交出这块字段的所有权，作用域出口仍按整值析构；被搬走的那块在方法里再析构一次就是双 free，不析构就是泄漏。今天这些形状已**全部报错**（此前靠 M6b2 的析构洞规则「碰巧」挡住，措辞说的是容器析构器，理由不对；含 `Deref` 的路径整条放行、for 循环投影走整值路径）。规则写成两条，边界写成第三条：

1. **借用接收者的部分搬出 = 禁止**。接收者拼写 `&self` / `&mut self` / `var self` / 裸 `self`（`ReadOnly`）都算借用；从 `self` 身上搬出一个 `needs_drop` 为真的字段、元组槽位或定长数组元素，直接报错。诊断与 G15 同族、共用一张措辞表（`cannot move out of field `inner` of `self` in a `var self` method because the receiver is an in-place borrow of the caller's value, which the caller still owns and destroys`，标签 `this move leaves a hole in a value the caller still owns and will destroy`；`&self` 用 `a borrowed reference`、`&mut self` 用 `a mutably borrowed reference`），并共用 `Reporter::borrowed_receiver_moves` 的 `(local, span)` 去重集——同一次搬移在读取路径与消费路径上各经过一遍也只报一条。
2. **per-leaf 放行（`owning_leaf_paths` + `has_partial_drops`）只对本帧拥有的 place 成立**。M6b2 允许从本帧的局部/参数上按静态叶子路径搬走一部分，因为 lowering 会清掉该叶子的 `$drop_flag`、容器出口只析构仍在位的叶子；但借用接收者的基座在调用方，本帧没有可清的 flag，所以这条放行**必须先被借用接收者判据挡掉**。实现里判据的顺序是「借用接收者 + `needs_drop(移动部分)`」先于 per-leaf 放行分支，且以 `!has_own_drop` 为条件：类型自己声明了 `impl Drop` 时仍按 `Drop` 措辞拒绝（析构契约更强，既有负例已锁定那套措辞）。
3. **`Deref` 投影不算搬出，`move self` 不归本条规则**。`unsafe { *self.raw }` 是读裸指针指向的位置、不是本帧拥有的值（M6b1 的析构形状闸兜底），四种接收者拼写口径一致，整条放行；`move self` 接收者的部分搬出继续由 M6b2 保守拒绝（措辞 `... because type `X` owns a value of type `Y`, which has a destructor`），不改成借用措辞；空 path 的整值搬出仍归 G15。三条规则按「整值 / 部分 / 指针投影」分工，不重叠、不双报。

反例（都应报错）：`fn unwrap(var self) -> Int { let taken: Inner = self.inner; ... }`、`fn unwrap(&mut self) -> Int { let taken: Inner = self.inner; ... }`、`fn scan(&self) -> Int { for item in self.items { ... } }`（`items: [Leaf; 2]`）、`fn pair(self) -> Int { let (a, b) = self.pair; ... }`（元组槽位）。不误伤的合法形状：读/复制 `Copy` 字段（`let copied = self.count`）、`var self` 里原地写字段（`self.count = self.count + 1`）、本帧拥有局部/参数上的投影搬出、`move self` 接收者的既有整值移动、`unsafe { *self.record }` 的裸指针读。回归：`crates/ql-borrowck/tests/borrowed_receiver_partial_moves.rs`（5 条：三种拼写负例 + `move self` 措辞边界 + 复制/写回正例，另含可复制字段放行）、`crates/ql-borrowck/tests/consuming_for_loops.rs` 里三条 for 投影负例改为借用措辞、`tests/ui/drop_move_field_of_{var_self,exclusive_receiver,shared_receiver}.{ql,stderr}` 三条 UI 负例。

**边界没有被打破**：本条仍只是"接收者拼写 + 移动状态机"上的判定——没有生命周期、没有可逃逸的引用、没有 region 推断；G15 的两条已知限制（调用点不诊断、`String`/`Bytes` 不在 drop 表）原样保留（`struct Text { body: String }` 这类类型的部分搬出仍不报，因为 `needs_drop(String)` 为假）；§4.3「借用不进路线图」的决定不变，G18 只是在既有接收者语义内把"借用不转移所有权"的**部分**面补齐。


### 3.5 检查器今天漏掉它们的原因（不是"还没做"，是"位置不对"）

移动状态机在 `crates/ql-borrowck/src/analyze.rs`，它对**初始化、读、写、移动**四类事件维护 `LocalState::{Available, Moved, Unavailable}` + 路径移动表。它能检出 `move self` 与 `move` 捕获，是因为这两处**显式记录了 `MoveOrigin`/`MoveReason`**（`crates/ql-borrowck/src/moves.rs:38-55`）。复制点没有任何事件：读一个 `let` 绑定被记成 `read_local`，传参被记成一个普通的 `Rvalue::Call` 参数。所以缺的不是"更强的分析"，而是**在"读"上加一次判定：这个读法如果是 droppable 类型，它其实是移动**。

要改的地方（每一处都给实参）：

- `crates/ql-borrowck/src/moves.rs:44-55`：`MoveReason` **已加**第七个变体 `MoveDroppableValue`（`:52-54`），诊断能说出"这里因为类型有析构而搬走了"
- `crates/ql-borrowck/src/analyze.rs`：在读一个 droppable 值的地方把 `read_local` 改成 `apply_consume`。落点是四个：绑定初始化（`let b = a`）、调用实参（`Rvalue::Call` 的每个 `CallArgument`）、结构体/数组字面量的元素、`return` 的操作数
- 判别"droppable"必须走 `crates/ql-typeck/src/drop_impl.rs` 的一个**递归查询**（不是当年的 `contains_ty`）——**已落地**：`drop_impl.rs:90 fn needs_drop` 按字段递归，`:55-57` 是递归的调用点，所以 G8/G9 不会漏

## 四、借用

结论：**今天没有借用，只有"取一个局部的地址得到一个裸指针"，且它必须写在 `unsafe {}` 里。借用（带生命周期的引用）不在路线图上** —— 这是本文最需要写清楚的一个"没有"。

### 4.1 今天的 `&x` 是什么

`&x` 是语法上的 address-of，类型是 `*T` / `*const T` / `*mut T`，不是引用。约束写死在 `crates/ql-typeck/src/typing.rs:1493-1530` 的 `ql_ast::UnaryOp::AddressOf` 分支（**实测于 2026-12-03**：操作数不再只是绑定，`&place.field`、`&place[index]`、`&tuple[i]` 以及 `&outer.inner.value` 这样的嵌套投影也接受，只要投影的**基**是局部绑定、参数或 `self`；后端对任意深度的投影都直接发 `getelementptr` 指向成员/元素槽位，不再把当时的值拷进新 `alloca`，所以写穿指针后从基绑定读回来能看到写入）：

| 约束 | 诊断 | 证据（实测于 2026-12-01） |
| --- | --- | --- |
| 必须在 `unsafe {}` 里 | ``taking the address of a value requires an `unsafe` block`` | `typing.rs:1502-1506`（消息在 `:1402`） |
| 操作数必须是有槽位的 place：局部绑定、参数、`self`，或由它们投影出的成员/元素 | ``cannot take the address of this expression; only local bindings, and fields or elements projected from them, can be borrowed into a raw pointer`` | **实测于 2026-12-03**：`target/own-doc/p10_address_of_field.ql`（`&h.value`）与 `p11_address_of_index.ql`（`&arr[0]`）现在都 ok，写穿后从基绑定读回可见；`&(41 + 1)`、`&call()`、`&build()[0]` 仍报这条诊断。判定在 `typing.rs:1533 fn address_of_place` / `:1561 fn address_of_index_place`；诊断在 `:1511` |
| 让 `*mut` 还是 `*const` 由**基绑定**是否 `var` 决定（投影沿用基的 const 性） | —— | `typing.rs:1597 fn address_of_binding_is_const`（`is_const` 在 `:1505` 取，基由 `:1583 fn address_of_base` 找），`&var` 与 `&var.field` → `*mut`，`&let`/参数 → `*const`；`*mut T` 可赋给 `*const T` 注解 |
| 参数可被取地址 | —— | `target/own-doc/p29_address_of_param.ql`：ok |
| 写穿需要 `*mut` | ``cannot write through a `*const` pointer; it was not declared `*mut` `` | `target/own-doc/p50_raw_alias.ql`：exit=9，写穿可见 |

`address_of_place`（`typing.rs:1533-1559`）在 `ExprKind::Name` 上只接受 `ValueResolution::Local`、`ValueResolution::Param` 与 `ValueResolution::SelfValue`，并**沿投影递归**：`ExprKind::Member` 要在 `member_targets` 里是字段（方法不是 place），`ExprKind::Bracket` 要求单下标且元素类型已知：数组接受任意下标（含运行期下标，后端按 index 操作数发 `getelementptr`），元组只接受范围内的非负**字面量**下标——运行期下标仍拒绝，因为元组只按位置投影。函数 `:1533 fn address_of_place`、`:1561 fn address_of_index_place`、`:1583 fn address_of_base`。它仍不是借用的前置，是**没有借用时的临时替代**：一个没有任何生命周期信息的地址，可以自由复制、自由逃逸、自由跨越作用域。

一个更要紧的事实：**`&f` 对 droppable 局部也照写不误**。`target/own-doc/p60_address_of_droppable.ql` check ok，MIR 里 `assign l5(_t2) = &l2(f)` 之后照常走 `run_cleanup c0`；`p` 复制到其他绑定没有限制。这就是 G10。

### 4.2 每个方法曾复制自己的接收者（已由 `&self` 改变）

接收者今天有五种拼写（`docs/design/builtin-methods.md` A.3）：`&self`（只读、按引用）、`&mut self`（可写、按引用）、`self`（按值）、`var self`（按 place + 写回）、`move self`（消费）。`&mut self` 与 `var self` 是同一种接收者的两个拼写，生成的代码逐字节同形。

这条是后来补上的：在此之前 `&self` **连解析都不通**（`target/own-doc/p8_extend_string_refself.ql` 报 ``expected parameter name``，`&` 在参数位置不是类型的一部分），于是每个方法都**按值收一份接收者**（`target/own-doc/p7_extend_string_self.ql`），对一个 `[Int; 1024]` 调一次 `values.first()` 是 O(n) 的复制。

`&self` / `&mut self` 落地后这条代价消失：第一个 LLVM 参数对三种按引用接收者都是 `ptr`，方法体里 `self` 的类型仍是实现目标类型（不引入 `Ref` 类型），`&self` 的 `&self as *const T` 直接得到**调用者的 place**，所以 `std.string` 的 `address_of` / `width_of` 这类取字段的函数体原样搬进 `&self` 方法即可用（实测通过，但因 `extend` 私有成员不随泛型体复制进消费者而**暂不采纳**，见 `builtin-methods.md` A.3）。`&self` 与 `var self` 的区别只有一处：调用点不再要求可写 place，`let` 绑定、参数与临时值都能调 `&self` 方法（`ramdon_tests/executable_examples/100_sync_ref_self_receiver.ql`）。仍然没有的：接收者重载（同一类型的 `&self` 与 `var self` 同名方法仍是一个身份）、借用检查、生命周期。

`var self` 的写回今天同包内已经可用：`target/own-doc/p42_var_self_writeback.ql`（`fn bump(var self)` + `c.value`）exit=82 —— 与 `builtin-methods.md` A.3 里"写回仍静默丢失（task-33）"的记录相冲突，那条记录已过期（另有 `p41_var_self_droppable.ql` 证明 droppable 类型上的 `var self` 能过 check，只是运行到 drop glue 时 ICE）。

### 4.3 决定：借用不进路线图

三个候选：

| 候选 | 优点 | 为什么否 |
| --- | --- | --- |
| 加生命周期引用 `&'a T` + 借用检查（Rust 路线） | 方法不再复制接收者；悬垂可查 | 需要一个完整的 region/生命周期推断、一套新的类型语法、一套新的错误信息；而标准库的设计**已经把所有权押在 `Drop` + 移动上**（`stdlib-api.md` 规则 8/9），生命周期是另一条平行的机制，两条同时长会把语言的教学面翻倍。另外 `principles.md:31` 的目标是"借用与移动推断"，但**推断**可以先用"复制 + 移动检查"满足，不需要新的类型构造 |
| 只加 `&self`（无生命周期，"方法接收者按 place 传、不可写"） | 方法不复制接收者，语法面最小 | **已采纳（2026-12-05）**，但按下面的口径：`&self` 不是类型、不是引用值，只是"这个接收者按 place 传、方法体不许写它"的一种拼写，所以不会造出可逃逸的 `&T`；缺失的仍是**生命周期检查**（`p60` 的裸地址照样能逃），`unsafe` 的责任不变，裸指针 + 显式 `unsafe` 仍是需要共享所有权时的唯一工具 |
| **不加，保持裸指针 + 显式 `unsafe`**（选这条） | 语义面不扩大；`unsafe` 把责任明确交回给写的人；性能问题留在 ABI 层（`builtin-methods.md` 允许的"接收者按引用传"优化自由度内解决） | 代价：每个方法复制接收者，大聚合上的方法很贵 |

选第三条，并给一条明确的缓解：**性能走 ABI 优化，不走语法**。`builtin-methods.md` A.3 已经把"接收者按值"与"接收者按引用传"的差别定为实现自由度 —— 也就是说，`fn size(self)` 的**语义**是拿一份副本（不可观察差异，因为它不修改原值），而**实现**可以只传地址。这条优化今天的落点是 `crates/ql-mir/src/lower.rs:676 fn takes_receiver`（为真时把 `*object` 经 `lower_expr_to_operand` 降成普通 `CallArgument`，接收者与普通实参走同一条路径）；旧版记的 `:1834-1842` 已漂移（今天 `:1834-1840` 是 `If` 分支的 `lower_scoped_block` 调用）。要动就在 codegen 侧动，不动类型系统。

### 4.4 没有借用意味着什么（诚实清单）

- **没有"只读视图"**：任何读都要么复制、要么 `unsafe` 取地址
- **没有"临时借用"的生命周期检查**：`&f` 的指针可以活过 `f`（`p60`），编译器不说一句话
- **所有共享都必须写 `unsafe`**：这仍然是"能力来自语言机制"的反例 —— 但它是有意的：**语言的机制是"所有权在绑定上"，不是"访问权限在类型上"**。共享内存属于 FFI/内存层，那一层本来就要 `unsafe`

## 五、与 `Drop` 的交互

结论：`impl Drop` 是**所有权的一个消费者**，不是独立机制。它只做一件事：把"值离开最后一个所有者"这件事变成一次调用。本节把这条规则落成可实现的判定。

### 5.1 复制点静默变移动："静默"对读者意味着什么

`docs/design/destructors.md` 第八节的规则（"`impl Drop` 的类型失去复制语义，复制点变移动点，不加任何新语法"）在所有权一侧的准确表述是：

> **复制点是否还是复制点，由类型的 `impl Drop` 是否存在决定；调用点看不出差别，看出来的地方是编译器在你继续用旧绑定时报的错。**

对写代码的人有四个可观察后果：

1. `consume(f)` 之后 `f` 不能再用（G2 的目标行为）—— 报 ``local `f` was used after move``
2. `let b = a` 之后 `a` 不能再用（G1 的目标行为）
3. **同一个类型的两个绑定不能再各自析构** —— 这才是规则的目的，不是"让用户多写一个 `move`"
4. 错误信息必须说出**为什么这次赋值是移动**：今天 `MoveReason` 的六个变体由 `crates/ql-borrowck/src/analyze.rs:4593` 的 `render_move_origin` 渲染成 "consumed here by `move self` method ..." / "captured here by `move` closure" / "consumed here by `return`" 这几句（次级标签的挂接在 `:1355-1359`），**没有一句说明"因为类型有析构"**。新变体要有自己的措辞，否则用户看到"这里消费了"却看不到原因

### 5.2 `move self`：接收者被搬走，调用方必须停止析构它

`move self` 是今天唯一"把接收者搬出调用方"的语法。目标语义是：**调用之后接收者的所有权在被调函数里，调用方的 `$drop_flag` 必须清掉**。

今天的 MIR 是反的。`target/own-doc/p33_drop_move_self.ql`（`let f = File { raw: none }; f.close()`）：

```
assign l3($drop_flag(f)) = true
assign l4(_t1) = close(l2(f))     // 接收者按值传进去，标志没清
branch l3($drop_flag(f)) ? bb2 : bb3
bb2: run_cleanup c0                 // 调用方又析构一次
```

而被调函数 `close` 自己的 body **今天会析构接收者**：`move self` 接收者按参数路径登记 drop（`crates/ql-mir/src/lower.rs:2732 register_param_drop`；`is_destructor_body` 在 `:2698` 保证析构器自身不重复登记），2026-12-02 探针 `g4` 的 MIR 里被调函数有 `$drop_flag(self)` 与 `c0 drop l1 @ s0`，调用方又在实参后清标志（`assign $drop_flag(r) = false`）。所以"被调方不析构 + 调用方析构"这个组合**已不成立**。

要改：~~`crates/ql-mir/src/lower.rs` 里 `move self` 方法的调用点要在接收者被降成实参之后调一次 `emit_drop_flag_clear`~~ **已落地（2026-12-02 复核）**：`emit_move_clears` 的调用实参点 `:2063` 已经在接收者降成实参后清 `$drop_flag`，探针 `g4` 的调用方 MIR 里可见 `assign $drop_flag(r) = false`。

### 5.3 `var self` 与重新赋值：赋值给 droppable 局部必须先析构旧值

`var self` 是"按 place 传 + 写回"，语义上**不复制接收者**（`builtin-methods.md` A.3）。它和 `Drop` 的关系只有一条：**写回一次 = 给这个 place 赋一次值**，所以下面三条赋值规则同样适用于它。

重新赋值的规则**已按这三条落地**（2026-12-07）：

```ql
var f = make()      // 旧值在这里出生
f = make()           // 旧值先析构，然后写新值
```

`target/own-doc/p27_drop_reassign.ql` 今天的 MIR 是：`branch l3($drop_flag(f)) ? bb_drop : bb_store`，`bb_drop: run_cleanup c0`（`c0 drop l2(f) @ s0` 本是作用域出口那条 cleanup，这里被提前执行一次），`bb_store: assign l2(f) = l4(_t1)` + `assign l3($drop_flag(f)) = true`。实现：`emit_reassignment_old_value_drop`（`crates/ql-mir/src/lower.rs:3696`）在两处 Assign 降级点（`:2122` 普通赋值语句、`:2281` 复合赋值/循环体那条）被调用，顺序是「先 `emit_move_clears`（`:3506`，RHS 移动清源标志）→ `assigned_droppable_local`（`:3664`）判 place → `drop_cleanup`（`:3714`，沿 scope 父链找该 local 已登记的 `CleanupKind::Drop`）→ `emit_drop_flag_check`（`:3753`）」，之后才是 store 与 `emit_reassignment_drop_flag`（`:3677`）。两个赋值路径共用同一函数，不再分叉。

所以"重新赋值"的完整规则是这三条：

1. `x = new` 且 `x` 是 droppable、标志为 `true` → **先跑一次 `drop x`，再写新值，再把标志置 `true`**；
2. 旧值被移动过（标志是 `false`）→ 检查跳过、不跑 `drop`，只写新值、置 `true`；
3. 新值来自 `x` 自己（`x = x`）→ 与第 2 条同：RHS 的移动规则先把标志清成 `false`，第 1 条的检查因此是空操作，等于"搬走再存回来"，不会二次析构。

覆盖范围：普通重赋值、条件分支/循环体内重赋值、含析构字段的聚合重赋值（聚合按 `drop_type` 整值析构，字段由 `render_drop_glue` 递归）。`var self` 的写回走同一个 Assign 降级点，所以"旧值先析构"对它同样成立（`var self` 的借用语义由 G15/G18 收口，见 §3.4 末）。证据：`crates/ql-mir/tests/drop_lowering.rs` 的 `a_reassignment_*` 六个用例、`fixtures/codegen/pass/reassign_drop_old_value.ql` + `tests/codegen/pass/reassign_drop_old_value.ll`、`ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`（运行期析构计数逐段断言，全对才返回 42）。

### 5.4 `defer` 与 `drop` 的顺序：已按设计落地

`destructors.md` 第三节定的是"先跑 `defer`，再跑析构，最后 `storage_dead`"。**这条今天已经是实现事实**，不是设计：`target/own-doc/p38_defer_vs_drop.ql` 的 MIR 里 `s0 cleanups=[c1] drops=[c0]`，`c0` 是 `drop l2 @ s0`、`c1` 是 `defer note(1) @ s0`，块序列是 `run_cleanup c1` 之后才 `branch $drop_flag → bb2: run_cleanup c0`。`crates/ql-mir/src/scope.rs:12-15` 的注释与字段（`cleanups` 与 `drops` 分开存）就是这个顺序的载体。

本文只补一条阅读提示（不重复 `destructors.md`）：**`defer` 是手写的清理，`drop` 是类型的清理，两者都跑完了才 `storage_dead`** —— 所以一个 `defer` 里看到的值是完好的，这是"先 defer 后 drop"唯一的语义意义（`defer` 可以救场，`drop` 不行）。

### 5.5 参数为什么（曾经）不析构（2026-12-02 已修，留作记录）

`target/own-doc/p26_drop_param.ql`（droppable `File` 作为参数传给 `fn take(v: File)`）的 MIR 里，被调函数当年是 `drops=[]`。**2026-12-02 复核：参数今天会析构**——`crates/ql-mir/src/lower.rs:2732` 的 `register_param_drop` 在 body 建立时为每个 droppable 参数（含 `move self` 接收者）登记 drop，`emit_scope_drops`（`:2811`）在退出时跑；`register_drop`（定义 `:2659`）在 `BindPattern` 侧的调用点是 `:2576`。探针 `g2` 的被调函数 MIR 里可见 `$drop_flag(v)` 与 `c0 drop l1 @ s0`。

这条今天"恰好安全"的原因正是 §5.2：调用方仍在析构接收者。**一旦 G1/G2/G4 按目标语义修掉（调用方不再析构被搬走的值），参数必须开始析构，否则所有 droppable 实参都泄漏。** 顺序不能反：两条改动必须一起落，先修哪个都会得到一半的语义。

### 5.6 返回：返回值写进 `$return` 之后不能再走作用域出口

`target/own-doc/p28_drop_return_local.ql` 的 MIR：

```
assign l0($return) = l2(inner)
branch l3($drop_flag(inner)) ? bb2 : bb3
bb2: run_cleanup c0     // 析构了刚返回的那个值
```

**2026-12-08 订正：G7b 带 projection 的字段/数组元素重赋值已修**（g7b `9eb9d2e9`：主路径 base 即有，残留的 per-leaf 容器 + 运行期下标双析构已改为「无静态 leaf 名时不发」，见 §3.4 G7b 行）。**2026-12-08 再订正：`var self` 的借用语义缺口已由 G15（整值）+ G18（部分）收口**（见 §3.4 末）；仍开的边界是 G15 的两条已知限制（调用点不诊断、`String`/`Bytes` 不在 drop 表）与运行期下标覆盖已 move 洞时的有意泄漏取舍。同一个问题也出现在 `return <droppable 临时>`：`target/own-doc/p52_return_temp_droppable.ql`（`fn make() -> File { return File { .. } }`）里返回值是 `_t0` 临时，没有标志也没有 drop。临时值自 M6b 起已按丢弃点析构，`return` 临时的扣除是否已完整覆盖未单独复跑（**未实测**）。

### 5.7 一条今天就已经成立的规则：析构器不能被调用

`target/own-doc/p67_explicit_drop_call.ql`（`f.drop()`）报 ``the destructor `drop` cannot be called; it runs automatically when the value leaves scope``。这条和第二节的"静默"是一致的：**用户唯一能触发析构的方式是让所有权结束**。所有权模型因此只有两个动作：复制（有 `Drop` 的类型不存在）与移动（= 所有权转移 = 将来的析构点换人）。

## 六、标准库 API 从所有权得到什么

结论：`docs/design/stdlib-api.md` 的规则 7/8 不是口味，是本节三条的推论。

1. **接收者：消费写 `move self`，借用写 `&self`，按值 `self` 在有析构的类型上是编译错误**。`impl Drop` 的类型按值 `self` 就是一次位拷贝，被调方多出一份 owner 会二次析构，所以 `check_owning_receivers`（`crates/ql-typeck/src/drop_impl.rs`）在**声明点**就拒掉它（实测于 2026-12-05，探针 `target/docsio/probe/recv/bad-receiver.ql`：``error: ...: `Owner` owns a value with a destructor, so the value is not copyable, and `by_value` takes it by value: a `self` receiver copies the owner, so the copy is destroyed while the caller still destroys the original``，hint 是 `take the receiver by `move self` so ownership moves instead of copying`；同一目录的 `good.ql` 里 `peek(&self)` 连调两次 + `consume(move self)` 收尾，exit 0；见 `destructors.md` 第八节）。于是只剩下两种接收者：`move self` 是唯一能把值消费掉、把"之后还能不能用"变成编译期事实的形态；`&self` 只借用，不复制也不消耗，`let` 绑定连 `var` 都不需要。这条的直接后果就是 `std.io` 今天的形状：`File` 用 `close(move self)` 消费，`is_open` / `read` / `write` / `seek` / `size` 全部用 `&self`（`stdlib/packages/io/src/lib.ql:153-252`，2026-12-05 实测，探针 `target/docsio/probe/single`，一个 `let file` 上连调五个 `&self` 方法）；`target/own-doc/p34_drop_move_self_then_use.ql` 证明两次 `close` 会被拒。

2. **返回堆值就是转移所有权，没有 opt-in 语法**。`fn open(path, mode) -> File` 返回的是一个新值，调用方成为它的所有者；没有 `unique_ptr`、没有 `#[must_consume]`、没有 `Result<File, _>` 上的所有权标注。今天这条已经按目标成立：G3（返回 droppable 局部）已修（`crates/ql-mir/src/lower.rs:1139` 在 `return` 之后清 `$drop_flag`），而 `open` 返回的 `File` 带 `impl Drop`、不可复制，`Result[File, IoError]` 里也只是一个 `File`。

3. **`free` / `close` 在所有权结束时消失**。`close_file` 是过渡替身（`stdlib-api.md` 规则 9），`free_string` 是 `String` 豁免的显式出口（`destructors.md` 第七节），2026-12-05 起 fail-closed：误释放返回非零、不崩进程（见 [standard-library.md](standard-library.md) 第七节）。**`String` 的豁免是本节唯一一处"所有权不覆盖"**：`let a = "x"; let b = a` 之后两个 `String` 共用一块缓冲、没有 `Drop`、谁都可以忘掉 `free_string`（`target/own-doc/p9_string_copy.ql` 与 `p36_droppable_holds_string.ql` 共同证明：一个 droppable struct **可以**持有一个它不拥有的 `String`，check ok）。这条豁免的成本是"`String` 不是资源"，收益是"不用改布局、不用给 `String` 加引用计数"。误释放已由 P0 闸门变成返回非零，但"忘了释放"仍是泄漏。本文接受它作为**过渡形态**：替代方案（`String` 有 `Drop`）会立刻撞上 G1（每一个 `String` 复制都是双 free），且要等六个前置条件——逐条见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md) 与本文第八节。

**同一容器的只读窗口：`StringView`（2026-12-06 落地，[String 所有权计划](../plans/2026-12-05-string-ownership-plan.md) 的 **P1** 范围；不改 P0 的「可复制 + 显式 `free_string` + 运行期 fail-closed」形态，也不碰 P2 的 `impl Drop for String` 禁令）**。既然 `String` 的生命周期由调用方手动结束，只读场景就不该再复制一份字节：`std.string` 新增 `pub struct StringView { cell: *const U8, length: Int }`，`String.view(&self) -> StringView` 借出「指针 + 字节长度」，零拷贝。**规则一句话**：*只需要读的地方传视图（`StringView` 参数或 `.view()`），需要写、替换、释放的地方仍然传 `String`*。视图不是所有者——它没有 `free` 入口（`free_string(text.view())` 是类型错误，见 `crates/ql-cli/tests/project_run_string_view.rs`），`copy()` 是唯一把视图变成新所有者（新 `String`）的路径；字面量也不会隐式变成视图，必须显式 `.view()`。这条与 P0 的 fail-closed 守卫同向：守卫只放行真正的 `String` 所有者，视图连门都进不去，所以守卫**不需要**为视图加例外。调用点没有任何 `String` 方法被静默改成按视图收参——`*_view` 变体是并列新增（详见 [standard-library.md §7 `std.string`](standard-library.md)）。已知限制：语言没有生命周期语法，视图的有效期靠调用点约定（被借的 `String` 堆块在视图使用期间仍存活），编译器不检查这一点。

## 七、未决问题与建议

每条给一个建议，不是给一个选项列表。

1. **`data struct` 与 `copy(...)`：实现、删除，还是"解析了但没人读"？**
   今天的状态是三者中最坏的：`data struct` 能解析（`influences.md:33`），`is_data` 标记保留到 HIR，**类型检查器不读这个标记**；`copy(...)` 未实现（`target/own-doc/p23_data_struct_copy.ql` 报 ``unknown member `copy` on type `Point` ``）；聚合 `==` 在 2026-12-04 起按结构比较（当年是「过 check 但后端拒绝」，`target/own-doc/p24_data_struct_eq.ql` 报 ``only supports integer, float, bool, or string equality comparisons``）。
   **建议：把 `data struct` 与本文第二节合并 —— 它不该是"值类型"的标记，因为所有类型今天都是值类型。** 若将来要它，它唯一有意义的语义是"这个类型按字段逐位可比"（值相等），那就落成 `Eq`/`Hash` 的自动派生，与所有权无关（派生 `Eq` 不需要 `Clone`）。`copy(...)` 建议删除：它是"我在这里复制"的语法，正违反第一条硬要求。

2. **droppable 类型最终要不要 `Clone`？**
   今天没有 `Clone`，`p63`/`p64` 证明连名字都解析不到。**建议：不要，且把这个"不要"写进 `destructors.md` 第八节的契约旁边。** 理由：`Clone` 是"我有办法复制一份资源"，它不是所有权的替代品 —— 一个 `File` 的 `clone` 只能是 `dup(fd)` 或 `open` 一次，两者都该由库显式写成 `dup(move self)` / `try_clone(move self) -> Result[File, Int]` 这样的**方法**，而不是一个隐藏的 trait 分派。方法的好处是它在调用点可见、可失败、可以在签名里表达所有权。

3. **`String` 在 droppable struct 里长期可接受吗？**
   **建议：可接受，但必须写成**规则**并标明过渡期**：*"`String` 不是资源，它是可复制的堆缓冲区；它的生命周期由 `free_string` 手动结束。"* 这条规则已经实测为真（`p9`、`p36`），但它不是永久的：把 `String` 放进 Drop 类型会复制出两个所有者——2026-12-05 实测 R2（`let s = a.text; free_string(s)`）与字段析构各 free 一次，运行期双 free 崩溃；且 `String` 字段不会被结构体析构（§3.4 G8 的口径是"需要递归析构的字段"排除 `String`）。所以 P2 之前，Drop 类型**不应**持有 `String` 字段，除非在 `drop` 体里就释放它且从不把字段交出去。实现口径不变：一个类型的"需要析构"= `impl Drop` 存在 **或**有需要析构的非 `String` 字段；P2 把 `String` 变成非复制 + `Drop` 后，这条豁免自然消失（见 [计划](../plans/2026-12-05-string-ownership-plan.md) 与本文第八节）。

4. **闭包捕获需要"按移动推断"吗？**
   今天只有显式 `move`，且**闭包本身不可 codegen**：`p15`/`p16`/`p17`/`p20`/`p32` 全部在运行期被拒（``LLVM IR backend foundation currently only supports a narrow non-`move` capturing-closure subset: immutable same-function scalar, `String`, and task-handle captures``）。捕获语义本身是清楚的（`move` 捕获 = 消费，`p18` 已报 used-after-move；非 `move` 捕获 = 读，`p19` 的 `String` 捕获 exit=3 且之后仍可用）。
   **建议：不要加"按移动推断"。** 闭包捕获是今天唯一显式 `move` 的位置，语义没有歧义（`move` 写出来就是消费，不写就是不消费）；推断会让"这个闭包调两次还安不安全"变成不可见的事实。真正要做的是**把 droppable 类型的捕获接进移动状态机**（今天 `ql mir` 里闭包节点 `cl0 move [captures: h@142..143]` 之外没有任何标志清除，见 `p16b`），以及等 codegen 的捕获子集扩到 struct（`crates/ql-codegen-llvm`）。后者的优先级高于前者：今天连跑都跑不起来。

5. **本文与其它设计文档的已知冲突（列出、不改）**
   - `docs/design/builtin-methods.md` A.3 记"`var self` 写回仍静默丢失（task-33）"：**已过期**，`target/own-doc/p42_var_self_writeback.ql` exit=82 证明同包写回可用
   - `docs/design/principles.md:13` 记"`*p = v` 指针赋值与指针算术未实现"：**已过期**——该句已在 `f6bdbf7f`（2026-12-03）改为"已落地（2026-12-02 实测）"；`*p = v` 与指针算术今天都能用（`target/own-doc/p70_write_through.ql` exit=9、`p71_ptr_arith.ql` exit=0）。本条冲突消解，保留仅作历史。
   - `docs/design/runtime-memory.md:19` 的"移动或借用或复制由编译器决定"是**设计规则三条**之一（同一份文档 `:24` 已写"没有借用语法"、`:32` 写"自动借用 未实现"、`:88` 写"语言层面没有生命周期与借用语法"），三处不矛盾；但 `:19` 这句单读会被当成"借用已由编译器决定"。**2026-12-06 已按建议修正**为"移动由编译器决定；借用与生命周期不在当前路线图（见 `docs/design/ownership.md` 第四节）"，本条冲突消解。
   - `docs/design/destructors.md:36` 记"具体实例化 `impl Drop for Holder[Int]` 已实测可用，`p19_generic_drop_concrete.ql` exit=0"：**这条今天成立**（2026-12-02 复核）——旧版这里写"今天这个二进制上不再成立：`p69` `ql run` panic 在 `renderer.rs:162` 的 `unimplemented!`"，而 `renderer.rs:162` 的 `RegisterCleanup` 今天走 `render_drop_glue`，全文件 0 个 `unimplemented!`，带 `impl Drop` 的程序能跑到运行期。
   - `docs/design/destructors.md:44` 记"`CleanupKind` 只有 `Defer` 一个变体"：**2026-12-02 已在原文档修掉**（该行现在写 `Defer { expr }` + `Drop { local }` 两个变体、`scope.rs:34-45`），本条冲突消解，保留仅作历史。
   - `docs/design/destructors.md:17-48` 的现状表里"结构体默认可复制 / 句柄结构体可复制"两条，在 §3.3 的九条探针下已经不只"可复制"，而是"可用被复制多次且双析构无诊断"——两份文档的口径不冲突，但 `destructors.md` 的表述弱化了严重程度

## 八、三种字符串形态与所有权

结论：`String` 的所有权不是一种形态，而是三种形态、三个阶段：**今天第一、第二种都已落地**（`StringView` 于 2026-12-06 起在 `stdlib/packages/string`，`cda4cc54` 引入、`e34c3d83` 扩充）；拥有型 `String` 是 P2（计划中）。所以本节把"今天已经强制的规则"与"今天没有强制的规则"分开写，避免把路线图读成现状。

### 8.1 三种形态

| 形态 | 状态 | 表示 | 所有权 / 释放 | 编译期强制 |
| --- | --- | --- | --- | --- |
| ① `String`（今天） | **已落地** | `{ ptr, i64 }` 16 字节（`crates/ql-codegen-llvm/src/abi.rs:19-24`） | 可复制；堆缓冲由调用方拥有，唯一释放出口是 `free_string`（`stdlib/packages/io/src/lib.ql:520`，P0 fail-closed 闸门：误释放返回非零、不崩进程） | 无。`needs_drop(String) = false`：`String` 不是 `Ty::Item`（`crates/ql-typeck/src/drop_impl.rs:120-130` 的 `needs_drop` 对其走 `_ => false`）；`collect_owning_items` 只遍历 `ItemKind::Struct` 的字段（`:80-82`），所以字符串不进 owning 集合 |
| ② `StringView`（P1） | **已落地（2026-12-06，`cda4cc54`；`e34c3d83` 扩充词法面）** | `pub struct StringView { cell: *const U8, length: Int }`（`stdlib/packages/string/src/lib.ql:131-134`）+ 20 个只读方法与 8 个词法方法（`stdlib/README.md:31`） | 不拥有、永不释放；只读消费按值传 | 无所有权义务（值语义视图） |
| ③ 拥有型 `String`（P2） | **计划中，不近期做** | 布局同 ①，但类型不可复制 + `impl Drop` | 所有权随移动转移；删除 `free_string` | 移动检查 + 析构；依赖六个前置条件，逐条见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md) |

形态 ② 的可行性已经在 `target/ownstring/probes/pview`、`pview2` 上实测（纯 stdlib 结构，`ql run .` exit 0，2026-12-05）；**2026-12-06 起它已不是“计划中”**：`cda4cc54` 把 `pub struct StringView` 与 `view()` 落进 `stdlib/packages/string/src/lib.ql:131`，`e34c3d83` 又补了 `find`/`slice`/`trim*` 等词法方法；本文旧句“`git grep StringView -- stdlib docs` 今天零命中”已过期（`stdlib/README.md:31` 记 `std.string` 共 60 个入口，含 `StringView` 的 20 个只读方法）。形态 ③ 今天连 `impl Drop for String` 都不允许（本文与 `destructors.md` 第七节）。

### 8.2 今天已经强制的规则（2026-12-05/06 实测）

1. `let b = a` 不移动、两侧继续可用（`ph_string_copy.ql` exit=0；`target/own-doc/p9_string_copy.ql`）。复制是 16 字节位拷贝，堆缓冲共用。
2. 传参、返回、放进聚合都是位拷贝，不转移所有权：`fn f(s: String)` 之后调用方仍可用 `s`；`p36_droppable_holds_string.ql` 证明一个 droppable struct 可以持有一个它不拥有的 `String`（check ok）。
3. 释放只能走 `free_string` 家族；2026-12-05 起入口先经 `std.memory.block_is_owned`（Win32 `HeapValidate`）确认是本进程堆上的存活块，不是就返回非零且不动内存（P0 闸门，`stdlib/packages/io/src/lib.ql:520`；同一守卫覆盖 `release_bytes` / `release` / `box_free` / `box_release` / `block_release` / `vec_release`）。`free_string("字面量")` 今天返回非零、进程存活，不再是 `0xC0000374` 崩溃（`ramdon_tests/executable_examples/105_sync_free_of_non_owned_string_is_refused.ql`）。
4. 把 `String` 放进可析构类型不会让 `String` 获得析构：`needs_drop` 的递归（`crates/ql-typeck/src/drop_impl.rs:120-130`）会跳过 `String` 字段，所以结构体析构不释放它的 `String` 字段——这是规则，不是漏洞。`impl Drop for String` 今天被拒，诊断是"`String` 的所有权在调用方，用 `free_string`"。

### 8.3 今天没有强制的规则（写清楚，别当成已实现）

1. **整值移动的检查面不完整**：`move self` 方法交还字段（`fn into_string(move self) -> String { return self.text }` 后再 free）与从 Drop 类型取字段（`let s = a.text; free_string(s)`）今天**都没有编译期诊断**，运行期是双 free 崩溃（探针 R1/R2，exit `-1073740940`，2026-12-05 实测）——注意这里的 `String` 正是未进 drop 表的那一类：借用接收者的部分/整值搬出自 G15/G18 起对有析构类型的**部分**已有诊断，但 `struct Text { body: String }` 这类"只拥有 `String`"的类型仍不在判定范围内（见 §3.4 末的已知限制）。旧版写“task-126 正在实现‘移动即消费’的整值检查”；2026-12-08 复核时该切片未并入 base（`git log` 未见移动检查提交），这里保留的是基线 `e9e4e68f` 的实测，**今天是否已随某分支变化未重跑（未实测）**。
2. ~~**枚举 payload 不受管理**~~：**已由 M6a 修正（2026-12-07，`0c61131b`）**——`collect_owning_items` 现在也遍历枚举变体字段（`crates/ql-typeck/src/drop_impl.rs` 的 `ItemKind::Enum` 分支），泛型实例经 `DropImpls` 的 `(ItemId, Vec<Ty>)` 键登记；MIR 在枚举构造/搬移/`?` 早退时登记 `$drop_flag` 与 scope-exit 分支析构，codegen 按 tag 生成 per-variant glue；`match` 里按值搬 payload 被 borrowck 拒绝（`tests/ui/drop_move_enum_payload{,_generic}.{ql,stderr}`）。本文档 2026-12-05 快照里的 E1/E2/E3 三个探针已过时，待用新实现复跑。验收：`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`、`178_sync_question_mark_drops_owned_locals.ql`、`179_sync_extern_enum_payload_drop.ql`。`String` 今天仍不受影响（它本来就不析构），P2 的拥有型 `String` 才依赖这条先修；机制记录见 `docs/design/destructor-mechanism.md` §4.7/§4.8。
3. **对 `String` 的编译期检查不存在**：编译器不跟踪"这块缓冲是否已释放 / 是否忘了释放"。`let b = a; free_string(a); free_string(b)` 在编译期合法——P0 闸门让第二次释放返回非零而不是崩溃，但它不是所有权检查。忘掉 `free_string` 仍是泄漏，P0 与 P1 都不解决。

（原先列在这里的"重赋值泄漏（G7）"已于 2026-12-07 修掉：赋值点先按 `$drop_flag` 条件析构旧值再覆盖，见 §五 5.3 与第三节 G7 行。）

### 8.4 计划

三阶段的边界、每阶段验收与"明确不做"见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。迁移方向：只读消费先迁到 `StringView`（P1 只新增类型与方法，不改任何现有 `pub` 签名），拥有型 `String` 等六个前置条件；在那之前本文 §六 规则 3 与 [destructors.md 第七节](destructors.md) 的过渡契约生效。
