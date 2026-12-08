# 析构与确定性释放

## 目标

结论：让"资源在离开作用域时自动释放"成为语言事实，且调用点不写任何东西。

三条硬要求：

1. 写资源的人只写一次 `impl Drop for X`
2. 用资源的人只写 `let f = open_file(path)`，不写 `close`、不写 `defer`
3. 泄漏与二次释放是编译期能查的错，不是运行期玄学

判断标准是语法层面：如果使用者还得记得"这里要手动收一下"，这个设计就没做完。`defer` 保留为**显式**清理手段（顺序敏感、非类型化的清理），但它不应该是资源管理的唯一手段。

本文是给实现方的契约。第 9 节把四步落地的验收信号逐条写死了，其余小节给语义。

## 一、现状（已实测）

结论：机制全缺，但地基（`defer` 的 cleanup 管线、`move self` 的移动检查）已经可用。

| 能力 | 状态 | 证据 |
| --- | --- | --- |
| `defer expr` 作用域退出执行 | 已实测可用，LIFO | `s1_order_exit.ql`：`defer stop(10)` + `defer stop(20)`，exit=20 |
| `defer` 在 `return` 路径执行 | 已实测 | `s3_return_defer.ql` exit=40 |
| `defer` 在 `break` 路径执行 | 已实测 | `s4_loop_defer_break.ql` exit=50；函数级 `s2_break_exit.ql` exit=30 |
| 循环体内 `defer` 每轮都注册都执行 | 已实测 | `q4_loop_defer_1000.ql` exit=1001（3 轮各 +1000） |
| `trait` + `impl Trait for X` 静态派发 | 已实测可用 | `trait Score { fn score(self) -> Int }` + `impl Score for Counter`，exit 符合断言 |
| 用户自己写 `trait Drop` 并 `impl Drop for X` | 已实测能编译能运行，但**编译器不认识这个名字** | `p2_drop_trait.ql` exit=0；去掉自己的 trait 声明后 `impl Drop for Body` 报 ``unresolved type `Drop` ``（`pn_drop_unresolved.ql`） |
| 作用域退出自动调用析构 | 已实测**会发生**（2026-12-02 复核，旧行“不发生”作废） | 带 `impl Drop` 的类型：`ql mir` 里该局部带 `drop_flag`、scope 的 `drops=[c0]`、作用域退出出现 `run_cleanup c0` 与 `drop lN`；`ramdon_tests/executable_examples/77_sync_destructors_run_at_scope_exit.ql` exit=42 |
| 结构体默认可复制 | 已实测 | `p18_copyable.ql`：`let b = a; consume(a); consume(b)` exit=3，无移动错误 |
| 句柄结构体可复制 | 已实测 | `pg_handle_copy.ql`：`*mut U8` 字段的 struct 连 `let w2 = w` exit=0 |
| `move self` 消费后使用被拒 | 已实测 | `v4_twice_take.ql` 报 ``local `f` was used after move ... consumed here by `move self` method `take` `` |
| `move` 闭包捕获整体消费 | 已实测 | `ps_move_capture.ql` 报 ``captured here by `move` closure`` |
| `trait impl` 一致性检查 | 已实测**已部分检查**（2026-12-02 复核） | 缺方法体、签名不符、多写方法仍放行；但重复 impl 报 `duplicate implementation`（`crates/ql-typeck/src/drop_impl.rs:295`），一个 `Drop` 里写两个 `drop` 报 ``duplicate `drop` in one `Drop` implementation``（`:387`），析构器返回类型必须是 `Void`（`:456`） |
| 泛型 `impl Drop for Holder[T]` | 已实测**明确拒绝**（2026-12-01 起是类型检查诊断） | `error: generic \`Drop\` implementations are not supported yet: \`impl[T] Drop for ...\` has no monomorphized destructor` |
| 具体实例化 `impl Drop for Holder[Int]` | 已实测可用 | `p19_generic_drop_concrete.ql` exit=0 |
| `defer` 里调方法 | 已实测**可用**（2026-12-01 修复） | 曾是编译器 panic（`u1_defer_method.ql` 报 `internal compiler error: prepared bool guard lowering ...`）；提交 `defer` 方法调用的 lowering 后，`defer trail.mark(1)` / `defer borrowed.scale(3)` 均按逆序执行，见 `ramdon_tests/executable_examples/74_sync_deferred_method_calls.ql` 与 golden `cleanup_method_call`。`String` 字面量实参已放开（2026-12-01，`fixtures/codegen/pass/cleanup_string_literal_argument.ql` 与其 golden） |
| `defer` 里调跨包函数 | 已实测后端拒绝 | `py_writefile_direct.ql` 报 `LLVM IR backend foundation does not support cleanup lowering yet` |
| `?` 真传播 | 已由 task-23 实现（2026-12-01 起是 `Result`/`Option` 上的真传播，`?` 只接受这两种值） | `p11_try4.ql` 当时的"exit=0，值原样留下"已作废；`?` 走的是同一套 `emit_scope_exit`，析构照常跑 |
| 运行期除零 | 已实测进程终止 | `p28_runtime_div.ql` exit=`-1073741795`（0xC000001D） |

三处关键代码形状（已读源码，非猜测）：

- `crates/ql-mir/src/scope.rs:34-45` 的 `CleanupKind` 有两个变体：`Defer { expr: ExprId }` 与 `Drop { local: LocalId }`；`MirScope.drops` 在 `:12-15`
- `crates/ql-mir/src/lower.rs:2874` `emit_scope_exit` 沿 scope 链向上，每层先逆序跑 `cleanups`（`RunCleanup`，`:2892`），再跑 `emit_scope_drops`（`:2811`），最后逆序 `storage_dead` 局部（`:2896-2901`）
- `crates/ql-codegen-llvm/src/emitter.rs:4472` 的 `supports_cleanup_action` 是对 `CleanupKind` 的**穷尽 `match`**（`:4478-4486`，含 `:4485` 的 `CleanupKind::Drop { .. } => true`，实测于 2026-12-02）——`CleanupKind` 再加变体时编译器仍会替实现方点名所有要补的落点

最后一条很重要：`CleanupKind` 加一个变体，编译器会精确告诉你少实现了哪些地方。实现方不需要自己找。

## 二、Surface：`Drop` 是编译器已知名字

结论：`Drop` 不做成 stdlib 包里的 trait，做成**编译器已知的、不可被用户重新定义的 trait 名**。

选项比较：

| 方案 | 优点 | 为什么否 |
| --- | --- | --- |
| stdlib 包（如 `std.core`）声明 `pub trait Drop` | 实现成本低，走现有 trait 机制 | `stdlib` 今天**一个 `trait` 声明都没有**（已实测：`**/*.qi` 与 `stdlib/packages/*/src/lib.ql` 全无 `trait`），且要每个 `impl Drop` 的文件都 `use` 一次；更重要的是它会变成"用户也能声明同名 trait"，而 trait 名今天**不参与方法选择**（`crates/ql-typeck/src/typing.rs:3969` 的 `select_method_target` 只按 `Impl`/`Extend` 和方法名匹配，实测于 2026-12-02），两个同名 trait 会静默冲突 |
| 用户自己声明（今天就能写） | 零实现成本 | 已实测：能编译、能 `b.drop()`、**但不生效**——退出作用域什么都不发生。这是最坏状态："看起来支持了" |
| 编译器已知名字 | 一处识别、语义唯一、诊断可写准 | 需要 `ql-resolve`/`ql-typeck` 里加一个名字判定 |

推荐形态：

```ql
// 等价于编译器内置的声明，用户不写这一行
// trait Drop { fn drop(move self) -> Void }

data struct File {
    raw: *mut U8,
    open: Bool,
}

impl Drop for File {
    fn drop(move self) -> Void {
        free(self.raw)
        return
    }
}
```

语义规定（实现方必须逐条落）：

| 规定 | 内容 |
| --- | --- |
| 方法集固定 | 恰好一个 `fn drop(move self) -> Void`。多一个、少一个、签名不同、返回非 `Void`、接收者不是 `move self` 全部是编译错误 |
| 每个类型最多一个 `impl Drop for X` | 第二个报 `duplicate implementation`（2026-12-02 复核 `crates/ql-typeck/src/drop_impl.rs:295`） |
| 孤儿规则 | `impl Drop for X` 只能写在本包里；对外部包的 `X` 实现报错。理由：析构器是布局级契约，跨包实现会让"这个类型的释放点在哪"无法静态确定 |
| `Drop` 不能被 `impl` 成别的东西 | `impl Drop for X` 之外不得出现 `impl` 别的 trait 为 `Drop`；`Drop` 也不能作为普通 trait 被 `impl Drop for Drop` 之类玩法 |
| `Drop::drop` 不参与方法查找 | 用户写不出 `b.drop()`——它与自有 `drop` 方法同名时会立刻变成歧义（已实测：`q2_ambiguous.ql` 报 `ambiguous method `m` on type `P`）。规定 `drop` 这个名字在实现了 `Drop` 的类型上不能再做 inherent 方法名，`ql check` 报错 |
| 内部调用不走名字查找 | drop glue 由 codegen 按 `MethodTarget` 直接调，不生成 `Drop.drop(b)` 形式的调用（已实测：UFCS 形态报 `cannot lower unresolved names`，`pq_ufcs_drop.ql`） |

`impl Drop for X` 是否要求字段都 droppable？**不要求**。今天所有聚合类型都可复制，"可析构"不是类型属性；只要类型的析构体自己能收干净就行。字段里有 `*mut U8` 是正常情况——那正是这个机制的用途。

泛型：**一期只支持具体类型 target**。`impl Drop for Holder[Int]` 已实测可用；`impl[T] Drop for Holder[T]` 已实测被后端拒（``does not support receiver parameter type `T` yet``）。泛型 Drop 必须等 `impl[T]` 的 monomorphization，列为非目标，并在诊断里明确写"泛型 Drop 尚未支持"而不是留一句后端错误。

## 三、Drop 顺序

结论：作用域内**先跑完所有 `defer`，再跑自动析构**；同层内 `defer` 逆注册序、析构逆声明序、字段按声明序。

这条规定看起来只是顺序细节，实际决定了一个具体场景能不能写：

```ql
let f = open_file(path)
defer log_handle(f)     // 想在这里看到还活着的句柄
```

如果析构先于 `defer` 跑，`log_handle(f)` 就是 use-after-free。反过来，析构永远最后，任何 `defer` 都能看到**完整的**作用域状态。这条"不论声明顺序，`defer` 一律早于析构"比"按声明顺序交错"更好解释、更好实现：`crates/ql-mir/src/lower.rs:2874` 的 `emit_scope_exit`（实测于 2026-12-02）今天就是"逆序 cleanups → 逆序 storage_dead"，drop glue 只要插在 `run_cleanup` 之后、`storage_dead` 之前，中间不需要再排出新的交叉顺序。

完整顺序表：

| 顺序 | 对象 | 方向 |
| --- | --- | --- |
| 1 | 本作用域的 `defer` | 逆注册序 |
| 2 | 本作用域的局部值析构 | 逆声明序 |
| 3 | 单个值的字段析构 | 声明序（先父后子） |
| 4 | 外层作用域重复 1-3 | 内层先于外层 |
| 5 | `StorageDead` | 在对应 local 的析构之后 |

临时值：**丢弃点析构已落地（2026-12-08 收口最后一个缺口）**。写作时"一期不析构临时值"的原因是 MIR 里临时值的 local 生命周期只到作用域、没有"用完即死"的分析（`crates/ql-mir/src/decl.rs` 的 `LocalKind::Temp`）；后续 M6b 按丢弃点插入析构（表达式语句、`let _ = ...`、块尾、match 臂尾、调用实参）。2026-12-08 复核又发现并修掉一个实测漏网形状：**语句位置、无 else 的 `if` 的 then 分支尾表达式临时值此前完全不析构**（探针 `if flag == 1 { make(sink) }`：期望析构计数 7、修复前实际 0；函数体尾的隐式 Void `if` 走 `lower_expr_into_target`，同一根因）。修法在 `crates/ql-mir/src/lower.rs`：then 块尾确实需要析构时，无 else 的语句位 if 改走按分支降级（`block_tail_needs_per_branch_discard`），由 then 块自己的 scope exit 析构尾临时值；then 尾不需要析构时仍走原值路径，既有 MIR/IR 不变。证据：`ramdon_tests/executable_examples/180_sync_if_stmt_then_temp_drop.ql`（语句位与体尾两种形状各 1 次、exit=42）、`fixtures/codegen/pass/if_stmt_then_temp_drop.ql`。"用完即死"的完整临时生命周期仍是后续阶段（第 9 节的四步之后）；在那之前不要提供返回可析构类型的链式接口（`open_file(path).read_into(buf)` 的句柄链会活到语句尾而不是立即释放）。

## 四、条件析构（被移动过的值不再析构）

结论：每个可析构的局部配一个 `Bool` drop flag，移动处清零，作用域退出先 `Branch` 再决定是否调析构。

为什么必须有：字段/局部在 `move self` 方法里被消费后，值已经在别处析构（或已经交出去），再析构一次就是 double free。而 `move self` 是今天唯一的显式移动入口，它的消费点 `ql-borrowck` 全都知道：

- `crates/ql-borrowck/src/moves.rs` 的 `MoveReason` 已有 `MoveSelfMethod { method_name }`、`MoveClosureCapture` 等变体
- `crates/ql-borrowck/src/analyze.rs:3060-3087` 的 `apply_cleanup` 在 cleanup 上重放表达式求值（`CleanupKind::Defer` 在 `:3069`），能把"清理表达式里发生的移动"算进状态
- 移动后使用今天已经报错（已实测 `v4_twice_take.ql`、`v3_drop_then_field.ql`）

MIR 形状（实现方照这个写）：

```text
l5 $drop_flag(f) Temp mutable=true  scope=s0     ; 每个可析构局部一个
...
bind_pattern f <- ...            ; 绑定后
assign l5($drop_flag(f)) = true ; flag = 1
...
; 任一移动点（move self 调用、move 捕获）
assign l5($drop_flag(f)) = false ; flag = 0  ← borrowck 标记，lower 插入
...
; 作用域退出
run_cleanup c0                  ; 先 defer
branch l5($drop_flag(f)) -> bb_drop else bb_skip   ; 再按 flag 分叉
bb_drop: eval <drop glue for f>  -> bb_skip
bb_skip: storage_dead f
```

要点：

| 要点 | 规定 |
| --- | --- |
| flag 的插入点 | 在 `ql-mir` 的 `lower.rs`，紧跟 `BindPattern`/`Assign`（初始化）与每个 `MoveReason` 消费点之后 |
| flag 的判定 | `TerminatorKind::Branch` 已存在，不需要新终结符 |
| flag 不清零的后果 | 二次释放；所以"移动"与"清 flag"必须是同一个位置、同一份 `MoveInfo` 数据源，不允许两处各算一遍 |
| borrowck 还要额外拒什么 | 今天"移动后使用"已拒（已实测）。`Drop` 类型被移动后**可以重新赋值**：赋值点在覆盖已初始化的 place 之前先按 flag 条件析构旧值，再把新值 store 进去、把 flag 置 `true`（2026-12-07 实现，见 `docs/design/ownership.md` G7 与 §5.3）。旧值被搬走过（flag 为 `false`）时那次检查是空操作，所以不会二次析构；`reassign 后恢复可用` 的既有行为保留（`docs/design/runtime-memory.md:40`） |

部分移动的代价必须现在写清。已实测：`o.inner.take()`（`move self` 方法作用在字段路径上）之后整个 `o` 仍可用（`pl_partial_then_whole.ql` check ok、run exit=3），因为字段是复制而不是移出。但一旦 `o` 有了 `Drop`，"字段被消费过"就必须影响"父值析构时跳不跳这个字段"，单一 flag 表达不了。

规定（这是本设计里唯一一处需要用户可感知的妥协，理由写在后面）：

- 第一版只实现**整局部一个 flag**；
- 若某类型的字段上出现过 `move self` 调用（`ql-borrowck` 已能看到 `PathMoveInfo`/`MovePathSegment`），且该类型实现了 `Drop`，则给出**编译错误**而不是错析构：``cannot move out of field `inner` of `o` because type `Outer` implements `Drop` ``；
- 同一条也适用于**外层没有自己的 `Drop`、但字段有**的情形：析构链是字段链，字段离开容器同样穿一个洞，所以诊断变成 ``cannot move out of field `inner` of `boxed` because type `Holder` owns a value of type `Inner`, which has a destructor``。数组元素（`arr[0]`）与元组槽位同理，诊断分别写 `an element`/`tuple slot N`；经由原始指针（`(*p).field`）的路径不算，它命名的不是任何本帧拥有的值。
- 四步之后的一步用**按字段 flag**（只对"静态检测到发生过字段移动"的类型生成，用户无感）换掉这条限制。

选"先报错后放开"而不是"先错析构后修"：错析构会以 use-after-free 的形式在用户程序里出现，代价不可接受；而这条限制**触发面很小**——只在"类型实现了 `Drop`"且"有字段被 `move self` 消费"两个条件同时成立时才出现。

## 五、早退出

结论：`return`/`break`/`continue` 走已有的 `emit_scope_exit` 路径，不需要新机制；`?` 与 trap 现在都不构成实现前提。

| 出口 | 析构行为 | 现状 |
| --- | --- | --- |
| 正常落到作用域尾 | 跑 | `emit_scope_exit` 已有 |
| `return` | 跑（沿途每个作用域各跑一次） | `defer` 在该路径已实测会跑（`s3_return_defer.ql` exit=40） |
| `break`/`continue` | 跑（只跑被退出的那些作用域） | `defer` 已实测（`s2_break_exit.ql`/`s4_loop_defer_break.ql`） |
| `?` 传播 | 跑 | `?` 已由 task-23 实现真传播，走的是同一套 `emit_scope_exit`（本节写的 `p11_try4.ql` 已作废） |
| 进程级终止（除零、显式退出） | **不保证** | 已实测 `p28_runtime_div.ql` exit=`-1073741795`。规定：文档不承诺 trap 路径上的析构 |

一条实测出来的坑，验收时必须绕开：**`return` 的值在 cleanup 之前求值**，所以 cleanup 里改局部变量改不动返回值。`p23_defer_write.ql`（`defer total = total + 100; total = 2; return total`）exit=2 而不是 102；`p4_defer_order.ql` exit=5 同理。推论：**不要用返回值观测析构**，验收点用副作用（文件被关、外部计数器、后续 `extern "c"` 调用）。
### 2026-12-01 的实测清单（本轮实现后逐条跑过）

| 行为 | 状态 | 证据 |
| --- | --- | --- |
| 数组 `[T; N]` 的元素按下标析构 | **已实现** | `ramdon_tests/executable_examples/81_sync_array_elements_drop_in_index_order.ql` exit=42（`[Item; 3]` 各析构一次，按下标 1→2→3 记成 `10203`）；golden `tests/codegen/pass/drop_glue_array.ll:8`（每个元素一次 `getelementptr` + `call void @ql_drop_glue_array_2_drop`；符号形如 `ql_<module身份>_<item index>_<name>`，见 `crates/ql-codegen-llvm/src/naming.rs:541-548`） |
| 元组的元素按下标析构 | **已实现** | `target\impl-drop2\probes\tup2.ql` exit=42（`(Item, Item)` 依次析构，记成 `102`） |
| 无自有 `impl Drop`、但字段有析构的聚合仍析构字段 | **已实现（传递式）** | `target\impl-drop2\probes\transitive.ql` 追加 `I`；`10b-array-of-drop` 从 0 次析构变为 `DD`；`06e-field-init` 从 0 次变为 `I` |
| 返回值内嵌局部不被被调方析构 | **已实现** | `target\audit-drop\18d-return-embedded-uaf` 从 `CE` 变为 `EP` exit=5（`make_mid` 里 `$return` 之后不再跑源局部的析构） |
| 移进聚合字段后源局部不再析构 | **已实现** | `movefield.ql` 从 `OII`（二次析构）变为 `OI`；`crates/ql-mir/tests/drop_lowering.rs` 的 `a_value_moved_into_a_struct_field_clears_its_own_drop_flag` |
| `&droppable` 逃逸 | **已拒绝（类型级诊断）** | `06h-address-escape` 报 `` error: cannot take the address of a value of type `Block` because it has a destructor ``；`crates/ql-borrowck/tests/drop_semantics.rs` 的 `taking_the_address_of_a_drop_value_is_rejected` |
| 数组/元组元素析构的签名收集 | **已修（曾 ICE）** | `r2-31-array-panic-min/a-minimal-1elem` 从 `internal compiler error: a destructor reached by drop glue should be collected`（`crates/ql-codegen-llvm/src/renderer.rs:271-287` 当时是 `expect`；今天 `render_destructor_call` 从 `:272` 起、缺签名时在 `:286` `return`，实测于 2026-12-02）变为 exit=0；收集侧改为按数组/元组递归，且 `render_destructor_call` 不再 `expect`（缺签名由 `crates/ql-codegen-llvm/src/emitter.rs:620` 的 `check_drop_glue_signatures` 在 `:684` 报 `a destructor reached by drop glue should be collected`） |

## 六、FFI 句柄

结论：目标形态是 `impl Drop for File`，调用方写 `let f = open_file(path)` 就没有下文。**这一形态已在 `std.io` 落地（2026-12-02，`c35b615c`；2026-12-05 `c52223e5` 收成一个类型）**，见第十节；本节下面两小节保留写作时的形状与推理，把“当时只能退到 `defer`”的路线记清楚。

### 写作时的同构写法（`std.io` 已不用它）

下面这段是 2026-12-01 写作时“`impl Drop` 还没落地，能怎么凑出等价行为”的示意：自由函数 + `defer`。**它今天仍然能编译运行**（2026-12-02 实测：把这段原样放进一个包，`ql check` exit 0、`ql run` exit 1——那个 1 是 `main` 的返回值，与写作时记的 `t1_handle_freefns.ql` exit=1 相符；`target/doc-io/probe/legacy-freefns`），但**不是 `std.io` 现在的形状**——`stdlib/packages/io/src/lib.ql` 在 2026-12-02 换成了带 `impl Drop` 的形状（当时是 `File` + `FileHandle` 两个类型，2026-12-05 收成一个，见第十节）。留着它是为了解释“当时为什么只能这么写”。

```ql
extern "c" {
    fn malloc(size: Int) -> *mut U8;
    fn free(block: *mut U8);
}

data struct File {
    raw: *mut U8,
    open: Bool,
}

fn open_file(size: Int) -> File {
    return File { raw: malloc(size), open: true }
}

fn close_file(file: File) -> Int {
    free(file.raw)
    return 0
}

fn read_into(file: File, slot: *mut U8) -> Int {
    return 1
}

fn main() -> Int {
    let f = open_file(16)
    defer close_file(f)        // 这句是设计要消灭的东西
    let slot = malloc(4)
    let n = read_into(f, slot)
    free(slot)
    return n
}
```

这段有两个"将就"，**今天的 `std.io` 两个都用不着了**（`std.io` 已换成下面第十节的 `impl Drop` 形状，2026-12-05 起只有一个类型；下面的代码按原样留着，所以里面还看得见 `open: Bool`——它只是“写作时那套”的标本，不代表 `std.io` 今天的形状）：
1. ~~资源类型上还挂着 `open: Bool` 这种手写状态位——等 `Drop` 与不可复制语义落地后删掉~~ **已在 `std.io` 里删掉（2026-12-02）**：`File` 不再带状态位，`File.is_open()` 读的是 record 里的 flag（`stdlib/packages/io/src/lib.ql` 的 `record_is_open`）。
2. `close_file` 返回 `Int` 而不是 `Void`：`free` 返回 `Void`，而 `-> Void` 的函数体里"调用语句不在块尾就不解析"（`stdlib/packages/io/src/lib.ql` 的 `release` 注释已记这条权宜）；`impl Drop` 的 `-> Void` 方法体里可以直接写裸调用（已实测 `r2_drop_bare_void.ql`、`r1_drop_body_void.ql` check/run 均通过）

**订正（2026-12-02 实测）**：下面这句旧版写“手动 `f.drop()` 今天可以写了…所以 `defer f.drop()` 不再 panic”——**不成立，`drop` 被禁止直接调用**。`marker.drop()` 报 `the destructor `drop` cannot be called; it runs automatically when the value leaves scope`（`ql run` exit 1，`target/doc-io/probe/drop-call`）；`defer file.drop()` 同样被拒（同一诊断，`target/doc-io/probe/io-defer-drop`）。把“`defer` 里的方法调用已能 lower”读成“可以显式析构”是两件事：前者说的是 `defer trail.mark(1)` 这类普通方法。今天的显式提前归还入口只有 `close(move self)` 与自由函数 `close_file(file)`（`close_file` 体内就是 `file.close()`；`close_handle` 已随 `FileHandle` 在 2026-12-05 删除），而 `defer file.close()` 实测可用（`target/doc-io/probe/io-defer-close` exit 0，写 10000 字节后读回 10000）。

### 目标形态（2026-12-02 起在 `std.io` 落地）

```ql
// 目标：不需要 defer，使用者不写 close（`std.io` 现在真是这个形状，且只有一个类型）
data struct File {
    raw: *mut U8,
}

fn open_file(path: String) -> File { ... }   // 自由函数，不是关联构造函数

impl Drop for File {
    fn drop(move self) -> Void {
        fclose(self.raw)
        return
    }
}

fn main() -> Int {
    let f = open_file("data.txt")
    f.read_into(buf)
    return 0                 // f 在这里自动关闭
}
```

`File.open(path)` 现在可用（2026-12-01 修复）。那条泛化修复本身仍然成立（`User.from_id(41)`、`User.double` 当值取用、`extend` 里的 `User.sentinel()` 都有回归：`ramdon_tests/executable_examples/75_sync_associated_function_calls.ql` 退出码 42），但**它的结论“本文档的示例可以按 `File.open(path)` 与 `open_file(path)` 两种写法给出”对 `std.io` 不成立**——`std.io` 的 `File` 上没有关联函数 `open`。实测于 2026-12-02：`File.open(path, OpenMode.Write)` 报 `unknown associated function `open` on type `File``（`ql run` exit 1，`target/doc-io/probe/io-assoc2`），因为真正建句柄的是自由函数 `open`（`stdlib/packages/io/src/lib.ql`），`File` 上挂着五个 `&self` 动作与 `close(move self)`（见第十节）。所以下面第十节的调用点示例一律用 `open(path, mode)`。

### 对 stdlib 的替换关系

**订正（2026-12-02，实测于 2026-12-02；2026-12-05 收成一个类型）**：本节旧版写“`stdlib/packages/io/src/lib.ql` 今天全是自由函数…**没有任何 handle 类型**”——**已不成立**。今天 `std.io` 就是本节目标里的形态：`File` 有 `impl Drop`、不可复制、既是唯一所有者又是调用面——五个 `&self` 动作（`is_open`/`read`/`write`/`seek`/`size`）加一个消耗动作 `close(move self)`，细节与理由见下面的第十节。所以下表“写作时”一列只作对照保留，迁移已经做完：

| 写作时（无 `Drop`） | 目标 | 今天（2026-12-05） |
| --- | --- | --- |
| `write_file(path, contents) -> Int` | 保留（一次性小写入不值得建句柄） | 保留；体内 `open` + `file.write` + `close`，析构兜底 |
| `read_all(path) -> (String, Int)` | 保留但契约补一句“调用方负责 `free_string`”；新增 `open_file`/`read_into`/`close` 句柄 API | 落地成 `read_file(path) -> (String, Int)`：`open` + `file.size` + `file.read`，函数体里**一次 `close` 都不写**，提前返回全由析构收 |
| `free_string(String) -> Int` | 保留（`String` 不析构，见第 7 节） | 保留，未变 |
| `release(*mut U8) -> Int`（私有） | 由 `impl Drop` 取代 | 私有层改叫 `release_record`：`File` 的析构与 `close` **共用这一个体**，进体先 `record_claim` 清 open flag，所以谁先跑谁关、后跑的那个是 no-op；`free` 仍由另一个私有 `release` 承担（`String` 块与路径块） |

`stdlib/packages/memory/src/lib.ql` 的 `Block`（`struct Block { address: *mut U8, size: Int }`）是最该先挂 `Drop` 的非泛型类型；`Box[T]` 挂不上——泛型 Drop 已被后端拒（`p17_generic_drop_impl.ql`）。这给出一条干净的验收对照：**同一份 `release_bytes` 语义，`Block` 能自动收，`Box[T]` 暂时不能**。

## 七、保持手动的部分（含 `String` 的明确取舍）

结论：不做 GC、不做引用计数、不加借用语法。`String` 的所有权分两段：**现在**保持可复制 + 手动 `free_string` + 运行期 fail-closed 闸门；**等 P2 的六个前置条件完成**后转为非复制 + `Drop`。两段的边界与验收见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。

`String` 是这套设计里唯一的真矛盾：它携带堆指针，可复制（已实测 `ph_string_copy.ql`：`let a = "hello"; let b = a; let c = a` exit=0），"可复制 + 有析构"在语义上不可同时成立——复制之后有两个所有者，析构哪一个都会漏，析构两个都会 double free。

当时的取舍（保留作历史，判断按今天更新）：

| 方案 | 后果 | 判断 |
| --- | --- | --- |
| `String` 变不可复制 + 可析构 | `let b = a` 变移动（复用现有 borrowck 移动检查，无新语法）；`fn f(s: String)` 传参即消费，今天"传两次"的代码全挂 | **P2 目标，今天不做**。当年记的理由是"影响面太大 + 等于同时改 ABI"——影响面部分成立，ABI 部分已撤回（见下）；真实成本是六种缺失机制，逐条见计划 §3.2 |
| `String` 保持可复制、不析构（当年写作"永不析构"） | `std.string` 全部函数签名不变；`read_all` 这类返回堆字符串的 API 由调用方 `free_string` | **当前阶段选这条**（过渡）。2026-12-05 起释放入口 fail-closed：误释放返回非零、不崩进程；代价写明：这是"**有堆内存但没有 RAII**"的例外，与第 2 节的要求 1 冲突，冲突点就在 `String`。**注意口径**：它今天不析构只因为 `needs_drop(String) = false`，不是设计上永不改变——P2 会翻转它 |

### 订正：当年拒绝理由里的 ABI 论据撤回

2026-11 的版本给"不做非复制 + Drop"记的理由是"`String` 的 ABI 是 `{i64 length, *U8 bytes}`，`c_string`/`text_base` 直接在它上面做指针算术，C 边界也按它传；先做这个等于同时改 ABI"。**这条理由不成立，本文撤回。** 证据：

1. **布局不变**：`String` 的 LLVM 聚合类型是 `{ ptr, i64 }` 16 字节（`crates/ql-codegen-llvm/src/abi.rs:19-24` 的 `llvm_string_aggregate_ty`）。给 `String` 加 `impl Drop` 只改作用域退出的析构 glue，不改布局；原句里 `{i64 length, *U8 bytes}` 的字段顺序也与实现相反（实现是 ptr 在前）。
2. **接口是文本 `.qi`**：跨包接口是 `stdlib/packages/string/std.string.qi`（首行 `// qlang interface v1`，内容就是源码签名）。改的是接口版本与源级兼容性，不是二进制 ABI。
3. **真实成本是六种缺失机制（其中"重赋值析构旧值"与"枚举 drop glue"已于 2026-12-07 修掉，"临时值析构"的丢弃点覆盖已于 2026-12-08 补齐最后缺口，余三项未做）**：枚举 drop glue（`crates/ql-typeck/src/drop_impl.rs:80-82` 只收 `ItemKind::Struct` 字段；`crates/ql-mir/src/lower.rs:3063-3072` 注释"until enum drop glue exists"；M6a 已补 variant payload 的 owning 判定、按 tag 的 drop glue 与构造搬入的所有权转移）、临时值析构（本文件第三节：早期"一期不析构"，M6b 起按丢弃点析构；2026-12-08 补齐语句位无 else if 尾临时值这一最后实测缺口）、`move self` 交还字段 / 字段搬出（实测双 free）、重赋值不析构旧值（G7，**已修**）、字面量纪律（字面量在只读数据段）、`&T` 参数类型（`&` 只在接收者位置）。逐条证据与报价见 [计划 §3.2](../plans/2026-12-05-string-ownership-plan.md)。

### `impl Drop for String` 的禁令（P2 前仍成立）

所以 `impl Drop for String`（或任何内建 `String`）**今天仍不被允许**，诊断写"`String` 的所有权在调用方，用 `free_string`"。P2 完成这六个前置后改为允许 `impl Drop for String` 并删除 `free_string`；在那之前，`String` 的误释放由运行时闸门兜底（见 [标准库的字符串层](standard-library.md)）。

其余留在手动侧：

- 无 GC、无引用计数、无 `Shared[T]`/`Weak[T]`/`Mutex[T]`（`docs/design/runtime-memory.md:42-58` 已记全部未实现）
- 无借用语法，用户写不出引用
- `defer` 保留：它是"顺序敏感、类型化不了"的清理（写日志、恢复全局标志），析构替代不了它
- 数组/`Vec` 的容量增长与元素析构：`Vec[T]` 已在 stdlib 里（`stdlib/packages/array/src/lib.ql:128` 的 `pub struct Vec[T]`），缺的只是它的元素析构（它按指针 + 容量手工管理，不走 `[T; N]` 的逐个析构）；**固定长度数组 `[T; N]` 与元组的元素析构已实现**（2026-12-01，按下标逐个析构）

## 八、一条不可绕开的语义决定：`impl Drop` 的类型失去复制语义

结论：`impl Drop for X` 一旦存在，`X` 的复制点变成移动点，**不加任何新语法**。

理由：这是本设计里最"语言层面"的决定，也是不这么定就走不下去的地方。可复制 + 有析构必然错：`let b = a` 之后两个变量都会在作用域退出被析构一次，同一个堆块被 free 两次。

三个候选：

| 候选 | 调用点 | 代价 |
| --- | --- | --- |
| 引入 `Clone` trait，可复制类型显式 `a.clone()` | 复制处要写 `.clone()` | 违反"调用点无仪式"；而且要新造一个 trait 与新一套方法查找 |
| 析构时靠引用计数判断"最后一个" | 无 | 违反"不做引用计数"（第 7 节），且要原子操作 |
| **`impl Drop` 的类型自动不可复制** | 复制点静默变移动，编译器负责报错 | 与今天的复制行为不同（已实测 `p18_copyable.ql` 是 exit=3，允许两次传参），需要诊断写得让人看得懂 |

选第三条。它复用的全是已有机制：`ql-borrowck` 的移动状态机、`MoveReason`、``local `x` was used after move`` 与 `may have been moved on another control-flow path` 两条现成诊断。实现上已给 `MoveReason` 加了 `MoveDroppableValue`（`crates/ql-borrowck/src/moves.rs:52-54`，2026-12-02 复核已落地），**不加语法、不加类型系统表面**。

用户可见的变化，必须接受：

```ql
// 目标语义下不再是"复制两次"，第二次传参报 used after move
fn consume(v: File) -> Int { ... }
let f = open_file(p)
consume(f)
consume(f)      // 报错：local `f` was used after move
```

这是"UNIX 式小原语"的取舍：唯一所有权靠类型标记，不靠调用点约定。代价是"想真的复制一份"变成显式的事（重新 `open_file` 或写自己的 `duplicate` 函数），我们接受这个代价，因为复制一个持有系统资源的值本来就该多想一秒。

这条规则同样管到**接收者**：`impl Drop for X`（或 `X` 的字段有析构）之后，`X` 的方法不能写成按值 `self`。按值 `self` 就是一次位拷贝——被调方拿到一份拷贝，转发给 `move self` 方法或返回时那份拷贝被析构，调用方自己的原值在作用域出口再析构一次（2026-12-05 实测：`target/lead13/p40/main.ql` 的 `wrap(self)` 转发给 `consume(move self)`，run 42 = 两次析构；去掉这层转发或把接收者改成 `move self` 就是一次）。所以接收者只有这几种写法：

| 接收者 | 语义 | 今天 |
| --- | --- | --- |
| `move self` | 所有权移动进方法，方法结束时析构 | 合法；MIR 里是 `$drop_flag(self)` 加 `c0 drop l1 @ s0` |
| `var self` | 原地借用，不拷贝 | 合法（但 `var self` 再转发给 `move self` 方法今天仍会二次析构，见 `ownership.md` G15 的剩余缺口） |
| `self` | 位拷贝一份有所有权的值 | **报错**：``X` owns a value with a destructor, so the value is not copyable, and `m` takes it by value`` |

### 带析构类型只能整值移动（2026-12-06 收口）

结论：带析构的值只能**整值移动**——`let b = a`、传参、`return r`、`move self` 接收者、往聚合字面量里写字段，都是把整个值搬走；但不能从它里面「拆零件」：字段（`holder.inner`）、元组槽位（`pair[0]`）、数组元素（`items[0]`）、枚举 payload（`match slot { Slot.Full(buffer) => ... }`）一律禁止搬出（取地址 `&x` 也被 G10 拒掉）。

为什么只能整值移动：析构函数是按**整个值**写的。`impl Drop for Frame` 的 body 拿到 `move self` 后，假定每个字段都还完整——`free_string(self.text)` 会释放 `text` 背后的缓冲区。若允许把 `self.text` 搬走，`self` 就变成一个「部分初始化」的值：它的析构函数仍会按 `needs_drop` 递归析构该字段（struct 逐字段、数组逐元素），于是同一块内存被释放两次；反过来，如果 MIR 干脆没给这个路径登记析构（今天的枚举 payload 绑定正是如此），那就是泄漏。两条路都不可接受，所以规则只有一条：**要拿走它的东西，就把整个值拿走**。整值移动不产生「一半所有权」：接收方在作用域结束时析构一次，调用方的 drop flag 在移动点被清零（`emit_move_clears`）。

**这条例则没有例外（2026-12-07，M6a）。** 曾经的 G17 例外放行了「在 `fn drop` 体里搬出 `self` 的字段」，理由是析构体要能把字段交给 `free_string`/`free_bytes` 这类外部函数。但字段搬出后 `self` 变成部分初始化的值：同一个 `move self` 析构体随后仍会按 `needs_drop` 递归析构该字段，于是同一块 payload 被析构两次（探针 `38_destructor_takes_field` 基线 `run=101`）。M6a 收回该例外：析构体里搬出 `self` 的字段改为编译期诊断 ``cannot move out of field `leaf` of `self` because type `Bundle` implements `Drop` ``；要在析构体里转移所有权，等后续的 `mem::take`。

今天的两处实现（`crates/ql-borrowck/src/analyze.rs`，2026-12-06）：
- `reject_field_move_out_of_a_drop_type`：字段/元组槽位/数组元素的按值读。守卫 =「被搬走的部分不可复制（`is_copyable_part`：`String`/`Bytes` 与带析构类型都不可复制）」+「外层类型带析构（自有 `Drop`，或只靠字段拥有）」。措辞对齐诊断 C0：`cannot move out of field `inner` of `value` because type `Holder` owns a value of type `Inner`, which has a destructor`；外层有自有 `Drop` 时写 `because type `Frame` implements `Drop``；元组槽位单独写 `tuple slot N`。
- `reject_enum_payload_move`：`match` 里按值绑定的 payload。措辞 `cannot move a payload out of an enum value because the payload is a value of type `X`, which has a destructor`。

证据：`tests/ui/drop_move_out_of_self.{ql,stderr}` 与 `tests/ui/drop_move_enum_payload.{ql,stderr}`（负例快照）；`fixtures/codegen/pass/drop_whole_value_move.ql` + `tests/codegen/pass/drop_whole_value_move.ll`（合法整值移动的 IR 黄金）；`ramdon_tests/executable_examples/117_sync_drop_whole_value_move.ql`（整值移动按预期恰好析构两次）；`fixtures/codegen/pass/reassign_drop_old_value.ql` + `tests/codegen/pass/reassign_drop_old_value.ll` 与 `ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`（重新赋值先析构旧值：旧值、新值各一次；搬走过的旧值不重复析构）；`crates/ql-borrowck/tests/drop_semantics.rs` 的四个用例。枚举析构的验收证据：`tests/ui/drop_move_enum_payload_generic.{ql,stderr}`（泛型实例化 payload 搬出同样被拒）、`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`（逐 variant 析构）、`178_sync_question_mark_drops_owned_locals.ql`（`?` 早退沿嵌套 scope 链析构已拥有局部并搬出 error payload）、`179_sync_extern_enum_payload_drop.ql`（仅凭 `pub extern enum` 接口声明的依赖形状）、`fixtures/codegen/pass/enum_question_mark_drops_owned_locals.ql`（IR 黄金源，`enum_question_mark_drops_owned_locals.ll` 由 tester bless）。

同一个坑的 codegen 那一半：销毁一个值时，哪一种实例化的析构函数被调用，由**被销毁值的类型**决定。`impl[T] Drop for Vec[T]` 每个实例化一个符号（`Vec[Int].drop` 与 `Vec[U8].drop` 是两个函数），所以`SignatureTable::destructor_for`（`crates/ql-codegen-llvm/src/layout.rs`）按"接收者类型**完全等于**被销毁的类型"选；具体实现（`impl Drop for Cell`，永不实例化）只有一个签名，它的接收者参数类型就是被销毁的类型，也算匹配。**不按返回类型猜、不"只有一个就用它"**：把 `Holder[Bool]` 交给 `Holder[Int]` 的析构函数传的是比形参更窄的值，LLVM 校验器**不报错**，被调方随后按错的布局读写。今天这种形状从静默错调变成诊断（`tests/codegen/fail/unsupported_destructor_of_another_instantiation_build.stderr`），根因已修（`DropImpls` 的键改成 `(ItemId, Vec<Ty>)`，见 `ownership.md` G16）：`impl Drop for Holder[Int]` 只对 `Holder[Int]` 生效，`Holder[Bool]` 没有析构函数、按字段销毁。这样 codegen 侧的严格匹配才总有那个签名可调，而不是把它变回"静默不析构"。

判定在**声明点**做，因为"这个类型不可复制"是类型级的事实，与调用点无关：`check_owning_receivers`（`crates/ql-typeck/src/drop_impl.rs`）在 `drop_impl` 的 `Checker` 里按 `needs_drop(方法所属类型)` 把所有 `impl`/`extend` 块的接收者判一遍。它只能在 typing 之后跑——`Drop` 的知识（`DropImpls`）是 `typing::analyze_module` 的产物，`typing.rs` 里拿不到。

本节规则的来处、边界与 G1–G17 十七个缺口各自的现状在 `docs/design/ownership.md`（第三节）：那份文档把"复制点变移动"定义为所有权模型的推论，并逐条列出每条例则今天还会放过的程序（droppable 值传参两次、返回 droppable 局部、`move self` 接收者标志不清、struct 不递归析构字段等）与各自的级别。其中"重新赋值不析构旧值"（G7）已于 2026-12-07 修掉，该行的证据写在 `ownership.md` §5.3；实现第 3/4 步之前先读那份的 §3.4。

M6（泛型 Drop、枚举 drop glue、跨包析构链）的缺口清单、语义增量、分阶段矩阵与工作量在 `docs/design/destructor-mechanism.md`（2026-12-07 以 `f6ad76b6` 为基线，62 个探针实测）。本文 §八 的 G17「析构体可搬字段」例外**已由 M6a 收回**（`877131f0`）：探针 `38_destructor_takes_field` 在基线上 `run=101`（同一 payload 被析构两次），现在是编译期诊断。M6a 的落地记录见该文档 §4.7。

## 九、分期落地（每步的可观察验收信号）

结论：四步，按现有流水线顺序切，每步都能用今天已有的命令验收。

流水线（`crates/ql-analysis/src/package.rs:32-37`）：`lower_module` → `analyze_types` → `lower_mir_with_typeck` → `analyze_borrowck`。注意 **borrowck 在 MIR 之后**，所以 drop flag 的"清零"信息来自 borrowck、插入动作在 MIR 层之后要回写或由 lower 预置位再被 borrowck 覆盖——实现方必须显式选一种，不要两处各算一遍。

| 步 | 位置 | 做什么 | 验收信号（可执行） |
| --- | --- | --- | --- |
| 1 | `ql-resolve` + `ql-typeck` | `Drop` 是已知名；`impl Drop for X` 的方法集/孤儿/重复检查；`drop` 与 inherent 同名报错 | `ql check` 对 `p29_missing_method.ql`/`pd_wrong_sig.ql`/`pe_extra_method.ql`/`p30_dup_impl.ql` 四种形状各报一条诊断；对 `p2_drop_trait.ql`（合法）仍 ok |
| 2 | `ql-mir` | `CleanupKind::Drop { local }` 新变体；`emit_scope_exit` 在 `run_cleanup` 之后、`storage_dead` 之前插析构；drop flag 局部与 `Branch` | `ql mir` 输出里，可析构局部带 flag、作用域退出出现 `branch ... -> drop` 与 `drop <local>`；`ql mir` 目前打印形如 `c0 defer close(a) @ s0`（格式串在 `crates/ql-mir/src/render.rs:90`，`render_cleanup_kind` 的 `Defer` 分支在 `:272`），新变体照此加一行 |
| 3 | `ql-borrowck` | 移动点清 flag；`Drop` 类型的复制点按第 8 节变移动；字段移动 vs `Drop` 的限制按第 4 节报错 | `ql check`：`v4_twice_take.ql` 仍报 used after move；`p18_copyable.ql` 在 `X` 有 `Drop` 后开始报错；`ql ownership` 事件轨迹里出现 flag 清零 |
| 4 | `ql-codegen-llvm` | 生成 drop glue：按 `MethodTarget` 直接调 `drop`，不经过名字查找 | `ql run`：`t2_handle_trait_drop.ql` 的 `File` 在 return 前被 `free`；用 `extern "c"` 观察点（如回调计数）或文件被关闭证明，**不要用返回值**（第 5 节） |

第 4 步会**编译报错**，编译器会逐个点名要补的地方——`CleanupKind` 的 `match` 落点今天是 7 组（`git grep -n 'CleanupKind::' -- crates`，2026-12-02 实测）：`crates/ql-codegen-llvm/src/emitter.rs:736`+`:739`、`:1838`+`:1849`、`:2894`+`:2903`、`:4479`+`:4485`（`supports_cleanup_action`）、`crates/ql-codegen-llvm/src/renderer.rs:173`+`:174`、`crates/ql-borrowck/src/analyze.rs:3069`+`:3083`、`crates/ql-mir/src/render.rs:272`+`:273`；另有 `crates/ql-mir/src/module.rs:148-149`、`crates/ql-mir/src/lower.rs:2814` 的 `let ... else` 解构。这是本设计对实现方最友好的一点，别绕过它去写 `_ => {}`。

第 3 步与第 4 步之间要处理一个顺序问题：borrowck 在 MIR 之后，flag 的清零点若由 borrowck 决定，MIR 层不能再猜。建议：**lower 只在初始化点插 `flag = true`，清零点由 borrowck 提供 `MoveInfo` 后由 MIR 补插**，并在 `crates/ql-mir` 里提供一个入口函数做这件事，避免流水线顺序被改动。

## 十、现状（2026-12-05 实测：一个类型）

结论：`std.io` 已经是第六节想要的目标形态——`File` 有 `impl Drop`、不可复制，忘了 `close` 也会真的把文件关掉；并且只有一个类型：`File` 自己是唯一的所有者，也是所有文件动作的调用面（2026-12-05 `c52223e5` 把 2026-12-02 的 `File` + `FileHandle` 收成了一个）。本节写清今天的形状、那层拆分的历史，以及逐条实测。

### 一个类型：拥有者兼调用面

```ql
pub struct File { record: *mut U8 }          // 唯一的所有者；impl Drop；不可复制

impl Drop for File {
    fn drop(move self) -> Void { ... }        // 作用域退出自动 fclose
}

impl File {
    pub fn is_open(&self) -> Bool
    pub fn read(&self, buffer: *mut U8, capacity: Int) -> Result[Int, IoError]
    pub fn write(&self, contents: String) -> Result[Int, IoError]
    pub fn seek(&self, offset: Int, from: SeekFrom) -> Result[Int, IoError]
    pub fn size(&self) -> Result[Int, IoError]
    pub fn close(move self) -> Result[Int, IoError]   // 唯一的消耗动作
}

pub fn open(path: String, mode: OpenMode) -> Result[File, IoError]
pub fn close_file(file: File) -> Result[Int, IoError]  // 体内就是 file.close()
```

行号（`stdlib/packages/io/src/lib.ql`，2026-12-05 复核）：`File` 在 `:137-139`，`impl Drop` 在 `:141-147`，`impl File` 在 `:149`（`is_open` `:153`、`read` `:166`、`write` `:185`、`seek` `:203`、`size` `:223`、`close` `:252`），`open` 在 `:261`，`close_file` 在 `:291`。

**五个方法用 `&self` 借用。** `&self` 按 place 传、方法体只读 `self`，调用点不要求可写 place：同一个 `let` 绑定可以连续调用 `is_open` / `read` / `write` / `seek` / `size`，不需要 `var`，也不消耗绑定（实测于 2026-12-05，探针 `target/docsio/probe/single`：一个 `let file: File = open(...)` 上连调 `is_open` → `write` → `write` → `size` → `seek` → `close`，`ql run` exit 0）。

**只有 `close(move self)` 消耗它。** 值移进方法、方法结束时析构，之后原绑定失效。2026-12-02 实测的“`File` 不可复制”在单类型下同样成立：`File` 是 `Drop` 类型，`let second: File = first` 是移动而不是复制，再用 `first` 报 ``local `first` was used after move``，note 是 ``consumed here because the type has a `Drop` implementation and is not copyable``（2026-12-05 复核，`target/docsio/probe/copy`，`ql run` exit 1）。

**删掉的三个入口。** `FileHandle`、`File.view`、`close_handle` 已随 `c52223e5` 删除：`first.view()` 报 ``unknown member `view` on type `File` ``，`FileHandle` 报 ``unresolved type `FileHandle` ``、`first.handle` 报 ``unknown member `handle` on type `File` ``，`use std.io.close_handle` 报 ``package `std.io` does not export `close_handle` ``（实测于 2026-12-05，探针 `target/docsio/probe/gone`；`git grep -n 'FileHandle\|close_handle\|\.view(' -- stdlib` 无命中）。

**`open` 失败只回 `Err`。** 失败路径是 `Err(IoError.Open)`，不返回半个 `File`、也没有“零句柄”值（实测于 2026-12-05，探针 `target/docsio/probe/failed-open`：打开不存在的路径得到 `Err(IoError.Open)`，`ql run` exit 0）。

### 历史：2026-12-02 的两类型面（2026-12-05 已收成一个）

~~`pub struct FileHandle { record: *mut U8 }`（可复制视图）+ `pub struct File { pub handle: FileHandle }`（拥有者，`impl Drop`）~~

- ~~`File` 只挂 `close(move self)` 与 `view(var self) -> FileHandle`；`is_open`/`read`/`write`/`seek`/`size`/`close` 挂在可复制的 `FileHandle` 上，用 `file.handle` 取。~~
- 当时拆的理由（2026-12-02）：没有 `&self`。`move self` 是一次移动；`self` / `var self` 在语言里本来就是引用而不是值（`crates/ql-mir/src/lower.rs:939-946` 只给 `move self` 登记析构），但要到 `8fcf263a` 才把依赖桥上的接收者改成按引用——在那之前桥把它渲染成按值 FFI 参数，`impl Drop` 类型在 wrapper 里多出一个 owner、进析构就把调用方还持有的文件关掉，于是“不消耗 owner 的调用面”只能靠另一个可复制类型。
- 它怎么消失的（2026-12-05）：`&self` 接收者落地之后，“不消耗 owner 的调用面”由 `&self` 直接提供，同一个 `File` 就能既当所有者又当调用面，于是 `FileHandle` / `File.view` / `close_handle` 一起删掉（`c52223e5`）。旧版推荐“`file.handle` 少一次调用”——今天没有这个选项，写法就是 `file.read(...)` / `file.write(...)`。

### 关闭只有一个决策点

两条路都走同一个私有体：

```
File.drop(move self)   ──┐
                         ├─> release_record(record) ─> record_claim(record) ─> fclose
File.close(move self) ───┘                         （清 open flag）
```

`record_claim` 把“读 flag”与“清 flag”放在同一个函数里（`stdlib/packages/io/src/lib.ql:618-620` 的注释原文：Reading the flag and clearing it happen in this one function so the "was it open" decision has a single implementation；`release_record` 的注释也写 This is the one body behind both `File`'s destructor and `close`），谁先到谁关，后到的看到 flag 已是 false 就直接返回成功。实测于 2026-12-05（探针 `target/docsio/probe/double-close`）：写 10000 字节后显式 `close(move self)`，之后方法接收者自己的析构再 release 一次，进程 exit 0、读回 10000 字节——析构再来一次不会二次 `fclose`。

显式提前归还有两个入口：`file.close()`（或 `defer file.close()`）拿关闭状态，`close_file(file)` 是自由函数形状（体内就是 `file.close()`）。实测于 2026-12-02（形状未变）：`defer file.close()` 之后写 10000 字节，`ql run` exit 0、读回 10000（`target/doc-io/probe/io-defer-close`）。**`defer file.drop()` 不行**：`drop` 被编译器禁止直接调用（`the destructor `drop` cannot be called; it runs automatically when the value leaves scope`，`target/doc-io/probe/io-defer-drop` exit 1）——这是对的，显式析构会绕过“只关一次”的唯一决策点。

### record 故意不释放

`release_record`（`stdlib/packages/io/src/lib.ql:634-648`）只 `record_claim` + `fclose`，**不 `free` record**：record 是 `malloc(16)`（文件指针 + open flag，`record_new` `:583-597`）。为什么不能在第一处 release 就 `free`：显式 `close(move self)` 之后方法接收者自己在方法出口还要析构一次（上一节的“关闭只有一个决策点”），那次析构仍要读 record 里的 flag 才知道“是不是已经关过”；record 若已释放，第二次读就是读已释放内存。代价是**每次 `open` 漏 16 字节**。

历史说明（2026-12-02）：这条在二类型面下的理由是“`FileHandle` 视图能比 owner 活得久，提前 `free` 会让还活着的 `h.is_open()` 读已释放内存”。视图删掉之后那个前提不存在了：`File` 是唯一所有者，最后一次 release 总是这个值自己的析构，理论上可以在析构里把 record 一并释放；**今天的实现没做这一步**（`release_record` 只 `fclose`），所以 16 字节的代价仍在，记为已知取舍，不是遗漏。

### 实测清单

本节的探针在仓库的 `target/docsio/probe/` 下，用从 `7ec2ed0f` 构建的 `ql` 运行（`cargo build -p ql-cli --target-dir target/docsio/cargo`）。仓库自带的 `target/debug/ql.exe` 在 2026-12-06 22:12 重新构建后已能读当前 `stdlib/packages/io/src/lib.ql`（`ql check stdlib` 退出 0），但本节数字没有用它重跑。

| 事实 | 证据 |
| --- | --- |
| 忘 `close` 也真的落盘 | 2026-12-05 探针 `target/docsio/probe/drop-flush`：只写不关、靠析构关闭，随后 `read_file` 读回 `"drop-flush"`，`ql run` exit 0；2026-12-02 `target/lead/probe/io-close` 写 10000 字节同结论 |
| `std.io` 的 smoke 全绿 | `ql test stdlib --link-input <libql_runtime.a>` → `23 passed; 0 failed`，exit 0（**2026-12-06** 复核；2026-12-05 时点 13 passed，2026-12-03 同样 13 passed） |
| 包内 `Drop` 在 `ql test` 下被正确转发 | `cargo test -p ql-cli --test project_test_current_package_destructor` → `2 passed`（含 `?` 提前返回那条） |
| 依赖包的 `Drop` 跨包可运行 | `cargo test -p ql-cli --test project_run_dependency_destructor` → `1 passed` |
| 一个 `let` 绑定连调五个 `&self` 方法 | 2026-12-05 探针 `target/docsio/probe/single`：`is_open`/`write`/`write`/`size`/`seek`/`close` 全在同一个 `let file` 上，退出码 0 |
| `File` 不可复制 | 2026-12-05 探针 `target/docsio/probe/copy`：`let second = first` 后使用 `first` 报 ``local `first` was used after move``（exit 1）；2026-12-02 `io-copy2` 同结论 |
| 二次关闭安全 | 2026-12-05 探针 `target/docsio/probe/double-close`：显式 `close` 后析构再 release 一次，exit 0、读回 10000 字节 |
| 失败 `open` 不返回半个 `File` | 2026-12-05 探针 `target/docsio/probe/failed-open`：`Err(IoError.Open)`，exit 0 |
| 删掉的 `FileHandle` / `view` / `close_handle` | 2026-12-05 探针 `target/docsio/probe/gone`：三条诊断；`git grep` 对 `stdlib` 无命中 |

## 十一、非目标与风险

结论：非目标是"这一版不做"，不是"以后不做"；风险里前两条已经在今天造成过编译器崩溃。

非目标：

1. 泛型类型上的 `Drop`（`impl[T] Drop for X[T]`）——被后端拒（已实测），等 monomorphization
2. 临时值的完整"用完即死"生命周期（`open_file(p).read_into(buf)` 这类链式临时句柄；丢弃点析构已随 M6b 落地、2026-12-08 补齐语句位无 else if 尾临时值，完整生命周期仍在四步之后）
3. `Vec[T]` 的元素析构——`Vec[T]` 存在（`stdlib/packages/array/src/lib.ql:128`），但它的元素析构没做。固定长度数组 `[T; N]` 与元组**已按下标析构**（2026-12-01）
4. `?` 传播时的析构——`?` 已由 task-23 实现，走同一套 `emit_scope_exit`
5. trap/进程终止路径的析构
6. 移动语义扩展到参数修饰（`fn f(move x: X)` 是解析错误，本期不引入）
7. 复制/克隆 trait
8. `String` 的析构——**降级为延后的目标**（P2）：P2 前 `String` 仍由调用方用 `free_string` 释放，释放入口 fail-closed（见[标准库](standard-library.md)与 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)）；P2 的前置条件与验收在计划里逐条列出，不是"这一版不做"的清单项

风险清单：

| 风险 | 现状证据 | 处置 |
| --- | --- | --- |
| `defer` 里调方法已修、可用来做显式 drop | 已实测 `74_sync_deferred_method_calls.ql`、`defer trail.mark(1)` 逆序执行 | "用户显式 drop"路径不再被这颗雷挡住；`String` 实参（字面量与变量）2026-12-02 也已实测可用（`defer stamp2(path)` exit 42，清理真执行） |
| ~~`defer` 里调跨包函数被拒~~ **2026-12-02 复核后作废** | ~~已实测 `py_writefile_direct.ql`~~ 今天实测：`defer stamp2(path)`（`stamp2` 在依赖包里、实参是 `String` 变量，函数体再调 `std.io.write_file`）`ql run` exit 42，且清理真的执行（目标文件被写出）。旧证据 `py_writefile_direct.ql` 记的是 `supports_cleanup_expr` 白名单曾经更窄 | 无需处置 |
| `trait impl` 一致性零检查 | 已实测**已补齐**（2026-12-01） | 缺方法体 `p29_missing_method.ql`→`missing method \`bonus\` in \`impl Score for Counter\``；签名不符 `pd_wrong_sig.ql`→`has the wrong signature: trait declares ... implementation declares ...`；多写方法→`method \`bonus\` is not a member of trait \`Score\``；重复 impl `p30_dup_impl.ql`→`conflicting implementations of \`Score\` for \`Counter\``。`crates/ql-typeck/src/trait_impls.rs` 覆盖这四类 + 泛型 impl 与默认方法体 |
| 部分移动与 `Drop` 冲突 | 已实测 `pl_partial_then_whole.ql` | 第 4 节：先报错，按字段 flag 落地后再放开 |
| 复制语义分化 | 已实测 `p18_copyable.ql` | 第 8 节：靠现有移动诊断，诊断文案要写清"`X` 实现了 `Drop`，因此不可复制" |
| 析构顺序与 `defer` 的相对关系被实现方改掉 | — | 第 3 节已定死：`defer` 一律早于自动析构。这是一条会被"按声明顺序"的直觉改坏的规定 |
| 二次释放 | 已实测 `v5_twice_drop.ql` 今天已被 used-after-move 拦住 | 显式调用已拦住；**隐式**析构依赖 flag，所以第 3 步的 flag 清零与移动判定必须是同一数据源 |
| 与 `?` 交错 | `?` 已由 task-23 实现 | 实现方已接同一套 `emit_scope_exit`；本设计不再需要额外约定 |
| 泛型 Drop 与泛型 `impl` 一起阻塞 | 已实测 `p17_generic_drop_impl.ql`、`p14_generic_impl.ql` | 排期上把泛型 `impl` 的 monomorphization 当前置 |

## 十二、一句话契约

实现方按第 9 节四步走，语义以第 2-8 节为准；有歧义时按这个顺序拍板：**调用点不写字** > **错误在编译期** > **实现成本低**。`String` 的 P0 闸门是过渡契约：释放入口 fail-closed、返回非零，但返回码只是诊断信号（调用方可以忽略），不构成"必须处理句柄"的契约；P2 见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。
