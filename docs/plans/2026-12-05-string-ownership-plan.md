# String 所有权计划：P0 闸门、P1 `StringView`、P2 拥有型 `String`

状态：P0 已落地（2026-12-05）；P1 已落地（2026-12-06 起）；P2 的六个前置条件已于 2026-12-08 **全部落地**（a 枚举 drop glue、b 字段搬移 flag、c 临时值析构、d 重赋值析构、e 字面量纪律、f `&T` 借用参数），但 P2 的 `String` 非复制翻转本身仍**延后**（§3 目标不变）。事实依据是设计研究 `target/ownstring/design.md`（revision `2560ce83…`，旧基线 `7ec2ed0f`，探针与复现方法见其 §7）。**基线口径**：本文件 §3.3 的迁移面计数是 2026-12-06 在 `main a7c96d7c` 上用 `target/ownstring/probes/scan_strings.py` 重跑的；同一脚本在更早快照 `e9e4e68f` 上的重跑结果里 String 各项与它相同（文件/函数数与差出的 std.sync 包见 §3.3 末注），而 `7ec2ed0f` 是 ownstring 报告的更早基线，两者不是矛盾。

结论：**P0（fail-closed 释放闸门）已落地并验收；P1（`StringView` 只读视图）是下一批；P2（`String` 非复制 + `Drop`）明确为"延后的目标"，依赖六个前置条件，现在不做。** 编译器 provenance 方案不采纳。明确不做 GC、引用计数与生命周期/借用语法。

## 0. 一览

| 阶段 | 内容 | 状态 | 量级 |
| --- | --- | --- | --- |
| P0 | fail-closed 释放闸门（只改 stdlib） | **已落地**（2026-12-05） | 3 个包、5 个函数体、7 个公开入口；+89ns/次释放 |
| P1 | `StringView` 只读视图（只改 stdlib，只新增） | 计划中 | 0.5 天；零现有签名变更 |
| P2 | `String` 不可复制 + `impl Drop`，删除 `free_string` | 前置条件已全部落地（2026-12-08）；翻转本身计划中，不近期做 | 编译器 ~2500–4500 LOC、6–10 周；六个前置已满足 |

## 1. P0：fail-closed 释放闸门（已落地）

### 1.1 落点

7 个公开释放入口，3 个包，全部在 stdlib，**零调用点改动**：

- `stdlib/packages/io/src/lib.ql:520` `free_string`
- `stdlib/packages/memory/src/lib.ql:132` `release_bytes`（`release` / `box_release` / `block_release` 经它继承，`:179` / `:233` / `:251`）
- `stdlib/packages/array/src/lib.ql:130` `vec_release`（`Vec.free` 方法转发到它）

机制：入口先经 `std.memory.block_is_owned`（Win32 `HeapValidate(GetProcessHeap(), 0, block)`）确认指针是本进程堆上的存活块；不是就返回非零、**不动内存**（fail-closed）。返回值 `0` = 已释放，非零 = 所有权错误。

### 1.2 行为（2026-12-05 实测）

字面量释放、同一字面量二次释放、`read_file` 结果二次释放、`release_bytes(字面量)`、`vec_free` 二次调用、`block_release(block_new(字面量指针))` 全部从 `-1073740940`（`0xC0000374`，堆损坏）变为"进程存活 + 返回非零"。回归放在三处：

- `stdlib/packages/io/tests/free_string_refusal.ql`（layer-three 回归）
- `crates/ql-cli/tests/project_run_free_ownership.rs`（公开入口端到端）
- `ramdon_tests/executable_examples/105_sync_free_of_non_owned_string_is_refused.ql`（可执行示例）

### 1.3 成本（ownstring 实测，2026-12-05）

`probes/pbench_orig` 对 `probes/pbench_gate`：3,000,000 次 `join_path` + `free_string`，`ql run .` 取 3 次最小值，扣除 ~1.1s 编译启动：**4.17s → 4.43s，+89ns/次释放（约 +9% 的 alloc+free 循环）**。实现侧应保留编译期开关（默认开）并附可复现脚本。

### 1.4 已知限制（不是所有权）

- 平台：`HeapValidate` / `GetProcessHeap` 是 Win32；当前唯一 target 是 `x86_64-pc-windows-msvc`。glibc 没有等价的 fail-closed 查询（`malloc_usable_size` 对非法指针直接崩）。
- ABA：闸门只证"是存活堆块"，不证"是这块 `String` 的块"；地址被复用后旧指针会通过校验。
- 归属：无法识别"本进程堆块但不归本库"。
- 语义：只防崩溃，不防泄漏、不防双所有者；C 侧释放仍不受保护。

### 1.5 验收

P0 的验收标准是**错误形态不再崩进程而返回非零**（1.2 的三处回归），并且 stdlib 包测试全过（测试套在补闸门之前对此零覆盖，所以新增用例本身就是验收的一部分）。P0 不改变任何现有 `pub` 签名，源码兼容。

## 2. P1：`StringView` 只读视图（计划中）

目标：给"只读消费"（write / format / parse / join / compare）一个按值传、零释放义务的类型，并为 P2 的 API 迁移准备目标形态。

形态（纯 stdlib，零编译器改动；`probes/pview`、`pview2` 在 `7ec2ed0f` 上实测可行，`ql run .` exit 0）：

```ql
struct StringView { cell: *const U8, length: Int }

extend String {
    fn view(&self) -> StringView {
        let base: *const U8 = self.cell()
        return StringView { cell: base, length: self.len() }
    }
}
```

约定：

- **只新增**：新的 struct、`view` 方法与只读方法（`len` / `is_empty` / `byte_at` / `starts_with` / `equals`）。不改任何现有 `pub` 签名——按值 `String` 参数面不动（`a7c96d7c` 复测为 254 个，见 §3.3）。
- `StringView` 不拥有内存、永不释放；`cell()` 返回 `*const U8`，`*(base + i)` 需要 `unsafe {}`。
- 必须在 P0 之后或同批上线才有意义：P1 本身不减少 `free_string`。
- 验收一律用 `ql run` / `ql test`，不用 `ql check`（`ql check` 对依赖包的 `String` 成员会误报 `unknown member cell`，接口解析不一致）。

## 3. P2：拥有型 `String`（计划中，现在不做）

### 3.1 目标形态

`String` 不可复制（`let b = a` 即移动）、带 `impl Drop`（作用域退出释放）、删除 `free_string`；`StringView` 保留给 FFI / C 与只读视图。前提是**布局不变**：布局仍是 `{ ptr, i64 }` 16 字节（`crates/ql-codegen-llvm/src/abi.rs:19-24` 的 `llvm_string_aggregate_ty`），`Drop` 只增加作用域退出 glue。

### 3.2 六个前置条件（**2026-12-08 全部落地**；a 枚举 glue M6a、b 字段搬移 flag M6 系、c 临时值析构 M6b/p2temp、d 重赋值 f6ad76b6 + G7b 9eb9d2e9、e 字面量纪律 litdisc 26db57aa、f `&T` 借用参数 refparam 6cfc0fc2 + b1borrow 6cef14c1）

顺序即实施顺序；逐条证据与探针编号见 `destructors.md` 第七节与研究报告 §2：

a. **枚举 drop glue**：**已由 M6a 交付（2026-12-07，`0c61131b feat(typeck,mir,codegen): generic and enum Drop glue with reassignment fixes`）**——`crates/ql-typeck/src/drop_impl.rs` 的 `collect_declarations` 把枚举变体的结构体/元组/单元字段全部收进 `DeclarationGlue.fields`（`ItemKind::Enum` 分支），泛型实例随 `DropImpls` 的 `(ItemId, Vec<Ty>)` 键登记；MIR 在枚举构造/搬移/`?` 早退时登记 `$drop_flag` 与 scope-exit 分支析构（`TerminatorKind::Question` + `lower_question_error_path` + `emit_scope_exit`），codegen 按 tag 生成 per-variant glue。原"`drop_impl.rs:80-82` 只收 `ItemKind::Struct`、`lower.rs:3063-3072` 注释 until enum drop glue exists"的现状描述已过时（那些行号现在是 `DropImpls` 的文档注释与 `?` 的 lowering）。验收证据：`ramdon_tests/executable_examples/177_sync_enum_payload_drop_scope_exit.ql`（逐 variant）、`178_sync_question_mark_drops_owned_locals.ql`（`?` 早退沿 scope 链析构）、`179_sync_extern_enum_payload_drop.ql`（仅凭 `pub extern enum` 接口声明），`tests/ui/drop_move_enum_payload{,_generic}.{ql,stderr}`（payload 搬出被拒），`fixtures/codegen/pass/enum_question_mark_drops_owned_locals.ql`（IR 验收源）。原报价 ~400–700 LOC。注意：这只装好了硬前置机制，`String` 仍可复制，P2 的翻转本身未开始。
b. **`move self` 交还字段 / 字段搬出**：**已由 M6a + M6b2 收口（2026-12-07）**——`move self` 接收者与自有 `Drop` 容器的字段/元组槽位/数组元素搬出一律编译期诊断（`crates/ql-borrowck/src/analyze.rs` 的 `reject_field_move_out_of_a_drop_type`，措辞 `cannot move out of field `x` of `y` because …`；`self.leaf` 与 `frame.leaf` 两形状 2026-12-08 复测均报错）；没有自有 `Drop` 的容器走**按叶子跟踪的部分移动**（M6b2：静态路径登记叶子 `$drop_flag`，搬走后容器出口跳过已搬走的叶子），实测搬出的局部恰好析构一次、容器不重复析构。2026-12-05 探针 R1/R2 的"无编译期诊断"现状已过时。原报价 ~100–200 LOC（实际落在 M6a/M6b2 的更大变更里）。
a. **枚举 drop glue**：`crates/ql-typeck/src/drop_impl.rs:80-82` 只遍历 `ItemKind::Struct` 的字段，枚举永远不进 owning 集合；`crates/ql-mir/src/lower.rs:3063-3072` 的注释写明"enum drop glue 存在之前"payload 不被析构。报价 ~400–700 LOC；这是硬前置——stdlib 到处返回 `Result[String, IoError]` 并用 `?` 传播。
b. **`move self` 交还字段 / 字段搬出**：`fn into_string(move self) -> String { return self.text }` 与 `let s = a.text; free_string(s)` 今天都无编译期诊断（2026-12-05 探针 R1/R2，运行期双 free 崩溃）；`emit_move_clears`（`crates/ql-mir/src/lower.rs:3504`）只清源绑定 flag，不清被搬容器。报价 ~100–200 LOC + 语义决策。
c. **临时值析构**：早期版本按 `destructors.md` 第三节"临时值一期不析构"处理；M6b 起按丢弃点析构（表达式语句、`let _ = ...`、块尾、match 臂尾、调用实参）。**2026-12-08 补掉最后一个实测缺口**：语句位置、无 else 的 `if` 的 then 分支尾表达式临时值此前完全漏析构（探针 `if flag == 1 { make(sink) }`：期望析构计数 7、修复前实际 0；函数体尾的隐式 Void `if` 同一根因），已在 `crates/ql-mir/src/lower.rs` 按分支降级修掉，见 `destructors.md` 第三节。报价 ~300–600 LOC。
d. **重赋值析构旧值（G7）**：**已修（2026-12-07）**——赋值点新增 `emit_reassignment_old_value_drop`（`crates/ql-mir/src/lower.rs:3696`），覆盖已初始化 place 之前先按 `$drop_flag` 条件析构旧值，再 store 新值、置 flag；旧值被搬走过时检查为空操作，不会二次析构。证据：`crates/ql-mir/tests/drop_lowering.rs` 六个用例、`fixtures/codegen/pass/reassign_drop_old_value.ql`、`ramdon_tests/executable_examples/120_sync_reassign_drops_old_value.ql`，见 `ownership.md` §5.3。原报价 ~50–150 LOC（实际约 90 行实现 + 测试）。
e. **字面量纪律**：字面量内存位于只读数据段（P0 闸门对字面量返回非零即证据）；拥有型 `String` 一旦 `Drop` 就会 free 静态指针。二选一：字面量类型改 `StringView` + 显式 `from_view`（源级破坏），或指针/长度里加"静态"标记位（hack，`adopt` 可伪造）。报价 ~300–800 LOC + 源级破坏。 **（2026-12-08 已落地：litdisc `26db57aa`——字符串字面量 `private unnamed_addr constant` 只读段按内容去重、整数为即时数；`crates/ql-codegen-llvm/tests/codegen_literal_data_ir.rs` 钉住。实现形状与本节两个备选不同：没有新增源级类型标记，owned/static 区分在 codegen 字面量渲染处完成，`free_string` 仍由 P0 闸门对静态指针 fail-closed）**
f. **`&T` 参数类型**：`fn f(x: &String)` 今天解析失败（`expected identifier path segment`；`&` 只在接收者位置）。新增引用参数类型报价 ~1500–2500 LOC，或把只读参数全迁到 `StringView`（无编译器工作，但签名破坏面大）。 **（2026-12-08 已落地：refparam `6cfc0fc2` + 自举 b1borrow `6cef14c1`——parser/AST `is_borrow`、HIR `TypePointer{is_const}`、borrowck 拒绝逃逸，`&mut` 给参考诊断；回归 `fixtures/codegen/pass/readonly_borrow_parameter.ql` + `186_sync_readonly_borrow_parameter.ql`）**

总量：编译器 ~2500–4500 LOC、6–10 周；其中 a、c 是"新机制"，不是补丁。

### 3.3 迁移面（2026-12-06 在 `a7c96d7c` 复测）

| 量 | 数字 | 说明 |
| --- | --- | --- |
| 按值收 `String` 的函数 | **254**（pub 88） | 每个都是 P2 的移动点 |
| 返回 `String` 的函数 | **78**（pub 36） | 生产者面 |
| `free_string(` 调用点 | **144** | 迁移后删除 |
| `\bString\b` 出现 | **599** | 51 个 `.ql`（stdlib + examples） |

两个基线并列，口径相同、不是矛盾：**本轮（2026-12-06，HEAD=`a7c96d7c`，`scan_strings.py` 重跑）** 是上表数字（254 / 78 / 144 / 599，51 个 `.ql`、918 个 `fn`）；**ownstring 旧基线（`7ec2ed0f`，2026-12-05）** 是 213 / 56 / 81 / 450（出处：`target/ownstring/design.md` 及其 §7 探针脚本）。两次快照之间 stdlib 与 examples 在增长，P2 的规模只会更大。补充：`a7c96d7c` 相对 `e9e4e68f` 只多合入 std.sync 包（2 个文件、37 个 `fn`、零 `String` 使用），所以 String 各项计数与 `e9e4e68f` 重跑完全一致（49 个 `.ql`、881 个 `fn`）。

### 3.4 验收 / 退出条件

P2 开工前必须依次满足：

- a：枚举 payload 的构造、匹配、析构在 `ql test` 下零泄漏零双 free（探针覆盖 `Result[String, E]` 与 `?`）——**机制面已满足（2026-12-07，M6a）**：`177`/`178`/`179` 三例按 `*mut Int` 计数器校验逐次析构顺序（泄漏或双 free 都会让退出码偏离 42），覆盖逐 variant、`?` 早退的嵌套 scope 链、以及 `pub extern enum` 的依赖形状；`Result[String, E]` 里 `String` 那部分要等 P2 把 `String` 变非复制后才会进析构，届时用同形状探针复验；
- b：**已满足**——自有 `Drop`/`move self` 的字段搬出被拒，其余静态路径的部分搬出按叶子标志安全析构（见 3.2 b）；
- c：**已满足（2026-12-08，p2temp 修复语句位无 else if 的 then 分支尾临时值）**——语句位置、`let _`、match 臂尾、块尾、调用实参、`if/else` 双分支尾以及无 `else` 的 `if c { f() }` 分支尾都在其出口析构（`ramdon_tests/executable_examples/180_sync_if_stmt_then_temp_drop.ql` 钉住）；
- d：**已满足（G7）**——重赋值旧值被析构；
- e：字面量到拥有型 `String` 的转换路径唯一且有测试；
- f：`&T` 参数可用，或只读参数已全部迁到 `StringView`。

六条全绿后才允许 `String` 变非复制并删除 `free_string`；在那之前任何一步都不能提前。

## 4. 明确不做

- 不做 GC、不做引用计数。
- 不把生命周期 / 借用语法放进路线图（见 `ownership.md` 第四节）。
- 不做隐式转换：`String` 与 `StringView` 只经显式 `view()`（P2 后加显式 `from_view`），没有自动强转。
- 不采纳编译器 provenance / `Owned[T]` 方案：合并点必然掉到"未知来源"，强度不如 P2、成本接近 P2 下半程，且不解决泄漏（研究报告 §3）。
- P0 闸门不是终点：忘掉 `free_string` 仍是泄漏，P0 与 P1 都不解决。

## 5. 风险与回滚

- 闸门性能：+89ns/次释放；用编译期开关（默认开）+ 基准守住，可回滚到无闸门版本。
- 闸门误判（合法块被判非堆块）→ 合法释放被拒、内存泄漏：用 stdlib 包测试 + 全矩阵守。
- `StringView` 与未来 `&T` 形态重复：P2 若引入 `&T`，`StringView` 不拆——FFI / C 侧仍需要它。
- 平台：闸门只在 Win32 可用；跨平台前先设计等价机制，或接受一段无闸门窗口。

## 6. 复现与参考

- 设计与全部实测：`target/ownstring/design.md`（§1 强制面、§2 分期、§4 闸门缺口、§7 附录）。
- 计数：`target/ownstring/probes/scan_strings.py`（python 3.11，扫 `stdlib/` + `examples/` 的 `.ql`）。本文件的数字是 2026-12-06 在 `main a7c96d7c` 上重跑的结果：51 个文件 / 918 个 `fn` / 599 次 `String` / 254 个按值参数 / 78 个返回 / 144 个 `free_string(` 调用。同一脚本在 `e9e4e68f` 上重跑得到 49 / 881 / 599 / 254 / 78 / 144——差出的 2 个文件与 37 个 `fn` 来自期间合入的 std.sync 包（零 `String` 使用），String 各项计数不变。
- 运行期证据二进制：`target/freebug/cargo/debug/ql.exe`（与 `7ec2ed0f` 同 commit）；`target/debug/ql.exe` 太旧，不认 `&self`，不可用。
- 闸门补丁与矩阵：`target/freebug/patched-stdlib`、`patched-matrix.txt`、`repro/target/matrix_raw.txt`；基准在 `probes/pbench_orig` 与 `probes/pbench_gate`。
- 决议的落点：`docs/design/ownership.md` 第八节、`docs/design/destructors.md` 第七节、`docs/design/standard-library.md` 第七节。
