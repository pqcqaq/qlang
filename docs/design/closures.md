# 捕获闭包机制（RFC）

> **Status**: Implemented P0 + P1① + D3（2026-12-07，分支 `m5-closure-p0`）　**Version**: v0.2　**Date**: 2026-12-07　**Baseline**: `9737fb1a`（M5 RFC 合入后的 main）
>
> 本文是 M5 的机制提案：解释「闭包字面量调用直接 0xC0000005」的根因，给出**可落地的分期最小集**（P0 止血 → P1 立即调用 → P2 栈环境 → P3 堆环境 + M6），并说明它与 `go`/fiber、函数指针 ABI（S5.4）、M6 泛型 `Drop`、M2 trait、M1 方法发现的接口。不是「设计一个完整闭包系统」——`dyn`/`Box<dyn Fn>`、`Fn` 约束、跨线程 `Send`/`Sync`、捕获 `&mut` 全部明确不做（§9）。
>
> 与 [`ergonomics-mechanisms.md`](ergonomics-mechanisms.md) 的关系：该文 §5 是 **M5 的缺口与排期审计**（探针 `cLocal*`/`cDirect`、3–5 周估价、5.5 风险、5.6 回归矩阵、5.7 验收）。本文把 M5 收敛成**可执行分片**（P0–P3），把崩溃根因、codegen 触点、诊断面补到 file:line，并订正该文与 `syntax.md` 中与实测不符的两处表述（§2.5）。两文冲突时以本文的机制细节为准，排期以该文为准。
>
> 关键词 MUST / MUST NOT / SHOULD / MAY 按 RFC 2119 解释。验收层：`[UI]` = `tests/ui` 诊断负例；`[IR]` = `tests/codegen/pass/*.ll` IR 金样；`[EXE]` = `cargo test -p ql-cli --test executable_examples`；`[CROSS]` = 跨包 fixture（`tempfile` 构造的依赖工程，见 `crates/ql-cli/tests/project_run_dependency_*`）；`[Sx]` = 阶段验收。
>
> 事实基线：**实测于 2026-12-07**，探针在 `target/m5design/probes/`（49 个 `.ql`，不进仓库），矩阵落盘 `target/m5design/probe-matrix.txt`；所有行为结论来自 `ql.exe check|run|mir|build --emit llvm-ir` 实跑。二进制由 `35c493ea` 构建（`CARGO_TARGET_DIR=target/m5design/cargo`）。行号在 `35c493ea` 树上逐条复核。

## 1. 决策摘要

**结论**：闭包问题不是「一个功能没做」，而是**表示层缺失 + 校验盲区**造成的**静默空指针**：捕获闭包值的 LLVM 表示被硬编码成 `null`（`renderer/mod.rs:5692-5699`），而"哪些捕获闭包能安全特化"的白名单（`closures.rs:346-460`）只检查**绑定到用户局部变量后**的调用根，闭包字面量**直接当 callee / 当实参 / 进聚合再取出**时校验不到，通用间接调用路径（`renderer/mod.rs:5404-5454`）又不判空，于是 `call null` → 0xC0000005。所以 M5 SHOULD 先止血、再分期打通，而不是直接做完整堆闭包：**P0+P1 建议立即做**（约 1.5 周），P2（栈环境 fat closure）排 P4 之后，P3（堆环境 + 泛型 Drop）以 M6 为前置。

| 项 | 决定 | 依据 |
|---|---|---|
| 崩溃性质 | **后端表示缺陷 + 校验盲区**，不是 parser/typeck 语义缺失；`ql check` 对全部崩溃用例 exit 0 | §2.2/§2.3 |
| 根因 | `Ty::Callable` 是单字 `ptr`（`abi.rs:67`）；捕获闭包 rvalue 渲染为 `"null"`；通用间接调用不判空 | §2.3 |
| 止血（P0） | **必修**：任何未被安全根证明的捕获闭包值 MUST 编译期报错；IR 层禁止 `call null` 兜底 | §5 |
| 立即调用（P1） | `((x)=>cap)(args)`、同函数内 `g(closure)` 特化为直接调用 | §5 |
| 栈环境（P2） | 捕获环境 + 生命周期，解锁**同步 HOF**（`array.any(values, (x)=>x>limit)`）；逃逸仍诊断 | §5/§4-B |
| 堆环境（P3） | 逃逸/返回/`move`/`go`/跨包；**依赖 M6 泛型 `Drop`** | §5/§4-C |
| 与 M6 顺序 | P0/P1/P2 **不依赖** M6；P3 MUST 排在 M6 drop glue 之后 | §6 |
| 不做 | `dyn`、`Fn`/`FnOnce`/`FnMut` trait 约束、共享捕获、捕获 `&mut`、跨线程 `Send`/`Sync`、闭包跨 FFI | §9 |
| 文档订正 | `syntax.md` 的 `move` 闭包「已实现」与实测不符；`ergonomics.md:294` 的「作实参报错」实测是崩溃 | §2.5 |

最小目标程序（P2 验收形态，项目模式，带 `std.array` 依赖）：

```ql
use std.array.any as any

pub fn main() -> Int {
    let limit = 2
    let values = [1, 2, 3]
    let found = any(values, (x: Int) => x > limit)   // 捕获 limit
    if found { return 42 } else { return 1 }
}
```

当前实测：非捕获版本 `any(values, (x: Int) => x > 2)` = 1（正确，`false`）；捕获版本 **exit -1073741819（0xC0000005）且无任何诊断**。

## 2. 现状与根因

### 2.1 已支持面盘点（S5.4 后：函数值 / 函数指针）

| 能力 | 现状 | 证据（探针 / 代码） |
|---|---|---|
| `(A, B) -> C` 一等函数类型 | ✅ 已实现 | `docs/design/syntax.md:578-585`；`type-system.md:50-52`；`abi.rs:67` |
| 具名函数当值：赋 `fn` 指针、作实参、作返回值、作 struct 字段 / 数组元素 | ✅ | `p24`=42、`p25`=42、`p09`=42、`s01`=42、`s02`=42、`s03`=42 |
| 非捕获闭包：绑定 / 立即调用 / 传参 / 返回 / 聚合 / 循环 / 嵌套 | ✅（降级为函数符号） | `p01`=2、`p02`=2、`p07`=42、`p09`=42、`p16`=82、`p17`=42、`s01/s02`=42；`renderer/mod.rs:5692-5696` |
| **捕获闭包**（不可变 local 捕获 + 同一函数内直接局部调用 / 普通控制流 / cleanup-guard 根） | ✅ 特化为「捕获当前置实参」的直接调用 | `p03`=42、`p06`=42、`p11`=42、`p15`=42、`p16`=82、`p19`=42、`p28`=41、`s06/s07/s10/s11/s12/s13`=42；`closures.rs:75-189`、`:346-460`、`:754`、`:1385`、`:1511` |
| 捕获**参数** / `move` / 返回捕获闭包 / 循环内逃逸 / `var` 切换 | ❌ 干净编译错误（后端 :86 / :342 文案） | `p05/p10/p12/p23/p27/s04/s14/s15` exit 1，见 §2.2 |
| 捕获闭包作 callee 被立即调用 / 作实参 / 进聚合再取出 | 💥 **0xC0000005** | `p04`、`p08`、`p18`、`p26` |
| 导入函数当值 / stdlib HOF（项目模式） | 部分 ✅（具名函数与非捕获闭包 OK），跨包值 lowering 仍在收口（S5.4） | 项目模式：`any(values, gt)`=1、`any(values, (x)=>x>2)`=1；`surface` L206/L275/L291 |
| `go` + 闭包 | ❌ 仅支持具名函数直接调用 | `p13`/`p14` exit 1；`renderer/mod.rs:316` |

### 2.2 崩溃复现矩阵（49 探针实跑，`target/m5design/probe-matrix.txt`）

| 探针 | 形态要点 | `run` exit | 诊断 | 结论 |
|---|---|---|---|---|
| `p04_cap_direct` | `let base=40; return ((x)=>x+base)(2)` | **-1073741819** | 无 | 捕获闭包立即调用崩溃 |
| `p08_pass_cap` | `apply((x:Int)=>x+n, 40)` | **-1073741819** | 无 | 捕获闭包作实参崩溃 |
| `p18_aggregate` | `let fs=[(x)=>x+n]; let f=fs[0]; f(2)` | **-1073741819** | 无 | 捕获闭包经数组元素调用崩溃 |
| `p26_capture_struct` | `struct Holder{f:(Int)->Int}` + 捕获闭包 + `h.f(2)` | **-1073741819** | 无 | 捕获闭包经字段 / 方法调用崩溃 |
| `p05_cap_param` | 捕获函数参数 `n` | 1 | :86 文案 | 编译错误（安全，但文案不可读） |
| `p10_ret_cap` / `p27_capture_ret_fn` | 返回捕获闭包 / 捕获后赋 fn 指针返回 | 1 | :86 文案 | 同上 |
| `p12_move_cap` | `move` 捕获闭包 | 1 | :86 文案 | 同上（**`syntax.md` 却称已实现**，§2.5） |
| `p23_ret_from_if` | `if` 内 `return` 捕获闭包 | 1 | :342 文案 | 同上 |
| `p13_go_capture` / `p14_go_noncap` | `go f()`（捕获 / 非捕获） | 1 | `go` 仅支持具名函数直接调用 | 编译错误 |
| `p20/p21_array_any` / `q_*` | 单文件模式 `use std.array.any` 等 | 1 | `imported value lowering` | 单文件 stdlib `use` 缺失（与闭包无关） |
| `p22_block_escape` | 探针自身语法错 | 1（check 也 1） | `expected expression` | 语法拒绝 |
| 其余 37 例 | 见矩阵文件 | 2/41/42/82 | 无 | 行为正确 |

**偏差事实**：上述 48 个语义/后端问题探针，`ql check` 全部 **exit 0**（只有 `p22` 语法错 check=1）。即「`ql check` 通过 ≠ 能跑」——后端诊断只在 `build`/`run` 出现。

### 2.3 根因（三层，逐层 file:line）

**(1) 表示层缺表示（崩溃直接原因）。** 函数值 ABI 是单字函数指针：`crates/ql-codegen-llvm/src/abi.rs:67` `Ty::Callable { .. } => Ok("ptr".to_owned())`。`Rvalue::Closure` 渲染时（`crates/ql-codegen-llvm/src/renderer/mod.rs:5675-5700`）：无捕获 → 渲染为函数符号 `@<closure_llvm_name>`（5692-5696）；**有捕获 → 字面 `"null"`**（5699 附近），同时 assert `closure.lowered_body.is_some()`。因此捕获环境根本没有进入值。

`p04` 的 MIR：`assign l2(_t0) = closure cl0 [captures: base@65..69] (x)=>x+base; assign l3(_t1) = l2(_t0)(2)`（`ql mir` 实测）；IR（`ql build --emit llvm-ir` 实测）：

```llvm
store ptr null, ptr %l2__t0
%t0 = load ptr, ptr %l2__t0
%t1 = call i64 %t0(i64 2)
```

而同文件又生成了 `define i64 @..._main__closure0(i64 %arg0, i64 %arg1)`（body 在，只会被特化直接调用）。注意 `abi.rs:130-151` 的 `is_supported_capture_ty` 只允许标量 / `String` / `TaskHandle`——即捕获闭包**从未被设计为可装载的值**。

**(2) 白名单只覆盖静态可追踪的调用根。** `crates/ql-codegen-llvm/src/emitter/closures.rs:75-189` 的 `prepare_closure` 生成特化函数：签名 = 捕获参数（按值，`by_reference:false`，命名 `capture_{name}`）+ 闭包参数（`:121-156`）；`:83-88` 在 `lowered_body` 为 None 时报 :86 文案。`closures.rs:346-460` `collect_supported_direct_local_capturing_closures` **只 stage `StatementKind::Assign` 且 `place.projections.is_empty()` 的 `Rvalue::Closure`**（`:361-391`），再按赋值流转判定 supported/conflicting；`closures.rs:754` 覆盖普通控制流根，`:1385`/`:1511` 覆盖 rvalue/operand 校验，`:1532` 发诊断。

关键盲区：**闭包字面量直接当 callee operand、当实参、或进聚合后再取出**时，MIR 落点是 `Temp` 而不是用户 local，`stage` 永不记录、`validate` 永不放行，也没有拒绝——于是"既没被特化、也没被诊断"，值走通用路径变成 `null`。

**(3) 通用间接调用路径不判空。** `renderer/mod.rs:5404-5454`（prepared indirect calls）：`let callee = self.render_operand(...); let Ty::Callable{params, ret} = &callee.ty else { panic!(...) };` 然后直接 `call {return_ty} {callee.repr}({args})`。`callee.repr` 为 `"null"` 时照发不误 → `call null` → 0xC0000005。同类路径还有 `:4751-4783`、`:4841`、`:4873`、`:5455`、以及 cleanup/guard 特化 `:2532`、`:2659-2671`、`:3088-3122`。

**(4) 语义门槛（MIR）。** `crates/ql-mir/src/lower.rs:2363-2410`：只有 `!is_move` 且每个 capture 的 origin 是 `LocalOrigin::Binding(hir_local)` 且 `!mutable`（`:2373-2381`）才收集 `capture_binding_locals`，全匹配才 `lowered_body = Some(lower_closure_body(...))`（`:2390-2398`）；否则 None → 后端报 :86。**捕获参数**（`LocalOrigin::Param`）、可变 local、`move` 目前都在这里被挡——这是"干净的语义拒绝"，P1/P2 要放宽的正是这一处。

### 2.4 影响面（用户 API）

stdlib 的全部 HOF 都是「函数指针」形状：`std.array.any/all/sort`、`option.map`、`result.map_ok`、`sync.Once.do`、`task.spawn_blocking`（`ergonomics-mechanisms.md:298-301` 亦如此记录）。P2 之前，带配置的回调只能用全局 / 手拆 env 规避。项目模式实测证明这不是理论问题：**非捕获闭包已可用、捕获闭包 0xC0000005**（`proj1`，`std.array.any`）。而 `ergonomics-mechanisms.md:294` 写的「捕获闭包作实参 → 报 narrow subset」与实测不符（是崩溃）——文档需要按本文订正。

### 2.5 事实订正（写进本文，供文档维护者同步）

1. `docs/design/syntax.md` 的 `move` 闭包段落（约 L608-620）称"已实现"；实测 `p12` 是 :86 编译错误。MUST 改为"语法接受、后端未支持（见 closures.md §5 P3）"。
2. `ergonomics-mechanisms.md:294` 说捕获闭包作实参报窄子集诊断；实测 `p08` 是 0xC0000005。MUST 改为"崩溃，见 closures.md §2.3"。

## 3. 语义定义（目标语义 / RFC 2119）

- **S1 值表示**：闭包值类型仍是 `(A, B) -> C`（语法不变）。捕获闭包的**运行值 MUST 携带环境**；MUST NOT 用 `null`/函数指针充当有捕获的闭包值。
- **S2 捕获规则**：捕获 = 按值复制该 local / 参数（Qlang 无隐式 move，见 `ownership.md`）；`move` 关键字 = 移动捕获，仅在 M6 的 move/drop flag 落地后对"带析构类型" sound（`destructors.md` §八、§九）。
- **S3 逃逸**：非 `move` 的捕获值 MUST NOT 逃逸出声明函数（`return`、存全局/`static`、经聚合传出）→ MUST 编译期诊断。`go`/fiber MUST 遵循 `concurrency.md` **C-03**（先求值后入队）与 **E-04**（实参按值进任务帧、`env` 复制进任务帧），因此跨 fiber 的闭包 MUST 是 `move` 或全部捕获可复制，且**环境复制而非共享栈**。
- **S4 ABI 边界**：裸函数指针 `(A)->B` 的 `ptr` 表示与捕获闭包 MUST 区分——捕获闭包 MUST NOT 隐式强转成裸指针表示（FFI/`extern "c"` 一律只收无捕获函数值）；显式转换只在无捕获时允许。
- **S5 调用一致性**：任何调用形态（变量调用 / 立即调用 / 字段 / 数组元素 / 参数间接调用）MUST 走同一条 lower 语义；MUST NOT 出现"某些位置能调、某些位置崩溃"。
- **S6 诊断完备性**：暂时不支持或无法证明安全的用法 MUST 编译期报错（位置 + 可执行修复建议）；**MUST NOT 生成 `null`/未定义行为**。本条是 P0 的硬验收。
- **S7 语言表面**：除已存在的 `move` 外不新增闭包语法；`(x: Int) => x` 是唯一写法（`|x|` 非 Qlang，`surface` L268）。
- **S8 与 trait/M2**：闭包 MUST NOT 要求实现 `Fn`(M2a) 或参与动态分发；不引入 `dyn Fn`。

## 4. 方案对比（≥3 方案）

### 4.1 方案表

| 维度 | A. 非捕获 thunk 降级 + 白名单特化 | B. 栈环境 fat closure（生命周期） | C. 堆环境 + M6 泛型 Drop |
|---|---|---|---|
| 表示 | 无捕获闭包 = 函数符号；捕获闭包**保持"特化直接调用"**，逃逸/动态位置一律诊断 | 值 = `{code_ptr, env_ptr}`（2 字）；env 在调用者栈 / 临时区，生命周期受控 | 值 = 单个 boxed 指针；布局 `{fn_ptr, env, drop_glue}`；环境可移交 |
| 解锁 | 已支持的静态根 + 立即调用 + 同函数参数位置（P1） | **同步 HOF**（`array.any(values, (x)=>x>limit)`）、回调、cleanup/guard 之外的普通参数位 | 逃逸/`return`/`move`/`go`/跨包 / 存 struct 字段长期持有 |
| 逃逸 | 全部诊断 | MUST 不逃逸；`go` 时环境复制进任务帧（E-04） | 允许（生命周期由 box 所有权管理） |
| `go` 并发 | 不支持（诊断） | 可用（复制 env；任务 ABI 已有 `env`/`env_size`，见下） | 最自然 |
| 跨包 / `.qi` | 零变更 | `(A)->B` 值跨包仍按既有函数值通道；含捕获闭包值的跨包传递需扩展（P2 可只支持同包） | 需 `.qi` 扩展 + 跨包 drop glue |
| ABI 影响 | **零** | `Ty::Callable` 1→2 字会影响 FFI/S5.4 已发布函数指针 → 需"裸 fn 指针 vs 闭包值"双表示（决策 D2） | 同 B + box 分配与 drop |
| 实现量 | P0 2–3 人日；P1 4–6 人日 | **2–3 周**（typeck/MIR env struct、codegen 双字 + thunk、borrowck 逃逸检查、`.qi` 兼容） | **5–8 周**（含 allocator、drop glue、`.qi`、M6 前置） |
| 依赖 | 无 | borrowck（已有逃逸/生命周期基础）、可用 MIR 降级；**不依赖 M6** | **MUST 等 M6**（drop glue 才能释放 env；`String` 现在是无 Drop 的纯位模式，见 `ownership.md`/`destructors.md` §七） |
| 风险 | 低（只是把静默 UB 变成诊断；P1 有编译期不可解析的边界） | 中（ABI 兼容、borrowck 新规则、`.qi`） | 高（双 free / 复制语义、`Send`/`Sync` 未定义、跨包） |

补充：任务 ABI 已经为 B/C 留好形状——`crates/ql-runtime/src/fiber/abi.rs:21` `pub unsafe extern "C" fn qlrt_task_spawn`，参数 `(thunk: extern "C" fn(*mut u8, *mut u8), env: *const u8, env_size: usize, out_size: usize, stack_size: usize)`；codegen 在 `renderer/mod.rs:298`/`:531` 已发 `qlrt_task_spawn(@thunk, env, env_size, out_size, 0)` 并声明在 `emitter/mod.rs:162`。即 `go` 的「thunk + env 复制」通道**已存在**，缺的只是闭包值如何产生 `env`。

### 4.2 结论

- **A 是 B/C 的兜底诊断层**，不是"放弃闭包"：它把 §2.3 的静默 UB 变成编译期错误，并顺手把已能工作的静态根扩展到立即调用（`p04` 这类最常见写法）。
- **B 是 M5 的用户价值点**（stdlib HOF + 捕获配置），且不依赖 M6；代价是 ABI 决策（D2）与 borrowck 逃逸检查。
- **C 依赖 M6，不该抢在 M6 前做**；否则会重演 `destructors.md` 里 String 的教训（无 Drop 时"复制=共享"，box 化会 double free）。
- 三方案可叠加落地顺序 **A → B → C**，每期结束时不支持的形态退化为「可读的编译错误」。

## 5. MVP 范围与分期

| 阶段 | 内容 | 验收 | 工期估计 | 依赖 |
|---|---|---|---|---|
| **P0 止血（必修）** | ① 校验面覆盖 `Rvalue::Closure` 出现在 **callee / 实参 / 聚合元素 / return** 时的全部位置，未证明安全即 `:86` 类诊断；② 通用间接调用路径在 `callee.repr == "null"` 时**不得** emit `call null`（内部错误断言或直接诊断）；③ `ql check` SHOULD 前置这些诊断（或在 `build` 前 dry-run），消除"check 过、run 崩" | `[UI]` 8 个负例（`p04/p08/p18/p26` + 变体）；`[IR]` 断言无 `store ptr null` + `call null`；`[S0]` **`ql run` 崩溃用例数 = 0** | 2–3 人日 | 无 |
| **P1 立即调用 + 同函数参数位** | ① `((x)=>cap)(args)` 特化为直接调用（MIR 已在，扩 `prepare_closure` 的根）；② `let f=捕获闭包; g(f)` 且 `g` 在本包可解析/内联时特化；③ 其余动态位置继续 P0 诊断 | `[IR]` 金样（捕获前置实参顺序）；`[EXE]` `p04`/`p08` 通过 | 4–6 人日 | P0 |
| **P2 栈环境 fat closure** | ① 值表示 `{code, env}`（仅对有捕获的闭包类型；裸 fn 指针保持 1 字，见 D2）；② 环境 struct 布局 + thunk；③ borrowck/后端逃逸检查（return/global/go 未 move 即诊断）；④ 同步 HOF 打通（`array.any` 捕获）；⑤ `go`：允许 `move` 捕获，env 复制进任务帧（C-03/E-04） | `[EXE]` 项目模式 `array.any` 捕获 = 42；`[IR]` fat closure 金样；`[EXE]` `go` + `move` 闭包 | 2–3 周 | P1 |
| **P3 堆环境 + M6** | ① boxed 环境 + drop glue（M6）；② `return`/跨包/存字段长期持有；③ 跨包 `.qi` 扩展；④ `Send`/`Sync` 规则留白但显式诊断跨 fiber 共享 | `[EXE]` 返回捕获闭包（`p10`/`p27`）可用；`[CROSS]` 跨包回调；`[S3]` 无泄漏（valgrind/ASan 或 `String` 计数） | 5–8 周 | **M6**、P2 |

**MVP 范围（P0+P1+P2 交付时）**：同一函数 / 同包的同步捕获闭包（含 HOF 回调）可用；逃逸形态给出**可读诊断**并指引 P3；`go` 支持 `move` 捕获；裸函数指针与 FFI 语义不变。

**非目标（本期不做，§9 详列）**：`dyn`/`Box<dyn Fn>`、`Fn` 约束、共享捕获（`&`/`&mut`）、跨线程 `Send`/`Sync` 保证、闭包跨 FFI/`extern "c"`、闭包参与 trait 解析（M2b `Iterator` 的 `map(|x| ...)` 只留接口）。

## 6. 与 M6 / M2 / M1 / `go` 的依赖顺序

- **M6（泛型 Drop）→ P3 的前置**：捕获环境一旦堆化，释放必须走 drop glue；`destructors.md` §七/§八/§九明确 String 在 M6 前是纯位模式、无 Drop、`impl Drop` 类型失去复制语义。P0/P1/P2 **不依赖** M6（环境在栈上，随调用帧结束）。
- **`go`/fiber**：P2 检查 `move` 捕获并用既有 `qlrt_task_spawn` 的 `env`/`env_size` 复制通道（`fiber/abi.rs:21`、`renderer/mod.rs:531`）；`concurrency.md` C-03/E-04 已把"环境 MUST 复制进任务帧"写成规范，P3 做堆化时需同时保证 **T-05**（结果 drop glue 在调用者 fiber / 任务 fiber 的执行归属）。
- **M2 trait**：闭包不参与 trait（S8）；但 P2 的 emitter/MIR 改动与 M2a 的派发改点都在 `ql-mir`/`renderer`，**并行需错开文件**（闭包集中在 `emitter/closures.rs`、renderer 的 callable/cleanup 路径；M2a 在 MIR 派发 + `tests/codegen`），冲突点 `renderer/mod.rs` 与 `.qi` 渲染，MR 时先合一方。
- **M1 方法自动发现**：无依赖；`values.any(|x| ...)` 这类**方法语法**要等 M1（`extend`/自动发现）与 M2b，不在本 RFC 范围。
- **S5.4 已发布函数指针**：P0/P1 零 ABI 变更，安全；P2 若改 `Ty::Callable` 表示，必须与 S5.4/FFI 一并决策（D2），避免破坏 `apply(size, text)`（`surface` L206）这类已可用用法。

## 7. 测试要求

- `[UI]`（P0 起每期）：不支持形态必须有 `.stderr` 负例，覆盖**四类位置**（callee / 实参 / 聚合元素 / return）+ 捕获参数 + `move` + `go` + 跨包 + `var` 切换；文案 MUST 用户可读（不得出现 `narrow subset`/`shipped roots` 这类内部词，P0 同时改写 `:86`/`:342` 文案）。
- `[IR]`：直接调用金样（捕获前置实参顺序）；立即调用金样；P2 fat closure 金样；断言**不得**出现 `store ptr null` 承载闭包值、**不得**出现 `call null`。
- `[EXE]`：本 RFC 附录 A 的 49 探针矩阵（P0 崩溃数 0；P1 `p04/p08`；P2 项目模式 `array.any` 捕获、`go`+`move`）。
- `[CROSS]`：`.qi` 函数值签名（S5.4 已有）；P2/P3 加跨包 HOF 回调 fixture。
- `[Sx]` 阶段门槛：**P0 = 全矩阵 0 崩溃**（硬门槛）；P1 = 立即调用/实参两类转绿；P2 = 同步 HOF 捕获转绿且逃逸仍报错；P3 = 返回/跨包转绿、无内存错误。
- 回归：现有 `callable_values` 类测试与 `p03/p06/p11/p15/p16/p17/p19/p28/s*` 不得回归（这些是白名单根，改动 `prepare_closure` 时尤其注意）。

## 8. 诊断设计（P0 同时执行）

- 新增诊断（示例文案，中文版可由 UI 层本地化）：
  - `E_CLOSURE_ESCAPE`: "捕获闭包会逃逸出当前函数；M5 当前只支持同函数内的捕获闭包。请用 `move`（P3 后）或把捕获值作为参数显式传入"。
  - `E_CLOSURE_DYNAMIC_POSITION`: "捕获闭包只能用在同一函数内可直接解析的调用位置；存进变量/数组/结构体后调用暂不支持（见 docs/design/closures.md P2）"。
  - `E_CLOSURE_GO`: "`go` 的闭包参数需要 `move`（环境会复制进任务帧）"。
- 定位：MIR lower 阶段能判定的（捕获参数/move/逃逸）优先在 `ql-mir` 报，让 `ql check` 也能看到；只有后端特化才知道的（动态位置）至少在 `build` 前报，禁止 `call null`。
- 保留内部错误断言：`renderer` 通用间接调用在 `repr=="null"` 时 `panic!`（fatal internal error），这是**最后一道防线**，正常路径 MUST 在校验阶段被拦截。

## 9. 非目标与理由

| 不做 | 理由 |
|---|---|
| `dyn`/`Box<dyn Fn>`、vtable | 无 trait 对象（M2a 明确静态分发，`trait-mechanism.md` §1） |
| `Fn`/`FnOnce`/`FnMut` 约束、闭包实现 trait | 需要 trait 约束 + 调用语法规整，M2b 之后 |
| 共享捕获（`&`/`&mut`） | Qlang 无引用类型；捕获一律按值，`&mut` 需借用系统 |
| 跨线程 `Send`/`Sync` 保证 | `concurrency.md` 尚无所有权/标记规则；P3 只诊断不保证 |
| 闭包跨 FFI / `extern "c"` | 裸函数指针无 env，见 S4 |
| 闭包方法语法 `values.any(|x| ...)` | 依赖 M1 方法自动发现 + M2b Iterator |
| 闭包类型名可写 / 显式 env 语法 | 保持表面最小；环境布局编译期生成 |

## 10. 给 lead 的决策项

| # | 问题 | 推荐 |
|---|---|---|
| D1 | P0+P1 是否立即插队（约 1.5 周，零 ABI 风险，崩溃归零） | **是**；崩溃是"静默 UB"，优先级高于任何新特性 |
| D2 | 函数值 ABI：维持 1 字裸 fn 指针 + 捕获闭包在 P2 用**另一种内部表示**（双字），还是等 P3 直接统一 boxed？ | **双表示**（裸指针不变，S5.4/FFI 零影响）；P3 再评估统一 |
| D3 | P1/P2 是否放宽"捕获参数/不可变参数"（现在 `lower.rs:2373-2381` 只收 `Binding`） | **放宽**（`Param` 是值、可复制，风险低） |
| D4 | `go` 的闭包语义：先只允许 `move`（推荐），还是允许复制捕获？env 复制进任务帧（E-04）是否足够？ | **只允许 `move`**；E-04 复制足够（P3 堆化后改为移交所有权） |
| D5 | 逃逸判定放 borrowck 还是 codegen 白名单？ | **borrowck 前置**（可让 `ql check` 报）；codegen 白名单只做 P2 过渡 |
| D6 | P2 之前接受"`array.any` 捕获仍报错"，还是把 P2 提前？ | **接受**（P0 止血先）；P2 排 P4 之后 |
| D7 | 跨包闭包值（`.qi`）在 P2 是否必须支持？ | P2 只支持**同包**，跨包排 P3（`.qi` 扩展与 drop glue 一起做） |
| D8 | 文档订正（`syntax.md` `move` "已实现"、`ergonomics:294` 的"传参报错"）由谁改？ | 随本文一起提 MR 或在 M5 正式开工时改；本文已记录事实（§2.5） |

**决策结果（2026-12-07 实施）**：D1 采纳并实施——P0 与 P1 的一部分已落地（分支 `m5-closure-p0`，基线 `9737fb1a`）：P0 崩溃止血（未证明可特化的捕获闭包值一律编译期报错，IR 不再出现 `call null`）、P1① 立即调用特化、D3 放宽（捕获不可变函数参数已可用，`p05` = 42）。P1②（同函数 `g(closure)` 特化，允许零工作量）未做；D2/D4/D5/D6/D7 按推荐保留，P2/P3 未动。详见 §12。

## 11. 开放问题

1. **P2 双字表示的传染面**：`Ty::Callable` 出现在 `struct` 字段、数组元素、`.qi`、FFI 签名里；需要确认"闭包值类型"与"裸函数指针类型"是否要在 typeck 层就分开（最干净但改动大），还是只在 codegen 区分（快但易漏）。
2. **`cleanup`/`guard` 根现有特化**（`renderer/mod.rs:2532`、`:2659-2671`、`:3088-3122`）与 P2 fat closure 如何合并：现有路径是"捕获当实参"的特化，P2 后同一闭包可能同时被特化调用与作为值传递，需确认不会出现两种表示并存。
3. **`TaskHandle` 捕获**（`abi.rs:130-151` 允许）在 `go` 语义下的所有权：与 `concurrency.md` T-05 的 join/detach 归属如何对齐。
4. **诊断信息面**：现有 `:86`/`:342` 的英文长句是否统一由 UI 层本地化（仓库现有诊断如何处理中英，需看 `ql-cli` 诊断渲染）。

## 附录 A 探针矩阵（2026-12-07 实测，`target/m5design/probes/`，落盘 `target/m5design/probe-matrix.txt`）

> **2026-12-07 实施后复测**（`m5-closure-p0`，44 探针）：`p04`=42、`p05`=42；`p08`/`p18`/`p23`/`p26`/`s04` 由 0xC0000005 变为 exit 1 的明确诊断；其余行与基线逐字一致。下表 7 行已按复测更新，其余保留基线记录。

| 探针 | 形态 | exit | 诊断/结论 |
|---|---|---|---|
| `p01_noncap_var` | 非捕获闭包绑定后调用 | 2 | ✅ |
| `p02_noncap_direct` | 非捕获闭包立即调用 | 2 | ✅ |
| `p03_cap_local_var` | 捕获不可变 local + 直接调用 | 42 | ✅ 特化直接调用 |
| `p04_cap_direct` | 捕获闭包立即调用 | 42 | ✅ 立即调用特化（2026-12-07 实施后） |
| `p05_cap_param` | 捕获函数参数 | 42 | ✅ D3 落地（2026-12-07 实施后） |
| `p06_nested` | 嵌套闭包 | 42 | ✅ |
| `p07_pass_noncap` | 非捕获闭包作实参 | 42 | ✅ |
| `p08_pass_cap` | 捕获闭包作实参 | 1 | 明确诊断（原 0xC0000005，2026-12-07 实施后） |
| `p09_ret_noncap` | 返回非捕获闭包 | 42 | ✅ |
| `p10_ret_cap` | 返回捕获闭包 | 1 | :86 |
| `p11_typed_fnptr_cap` | 捕获闭包显式标注后调用 | 42 | ✅ |
| `p12_move_cap` | `move` 捕获闭包 | 1 | :86（文档称已实现，§2.5） |
| `p13_go_capture` | `go` 捕获闭包 | 1 | go 仅具名函数 |
| `p14_go_noncap` | `go` 非捕获闭包 | 1 | 同上 |
| `p15_if_branch_cap` | if 分支内捕获闭包 | 42 | ✅ |
| `p16_two_closures` | 两个捕获闭包 | 82 | ✅ |
| `p17_paren_var` | 括号化变量调用 | 42 | ✅ |
| `p18_aggregate` | 捕获闭包进数组再调用 | 1 | 明确诊断（原 0xC0000005，2026-12-07 实施后） |
| `p19_alias2` | 别名链 | 42 | ✅ |
| `p20_array_any` | 单文件 `use std.array.any` + 捕获闭包 | 1 | imported value（非闭包） |
| `p21_array_any_nc` | 同上 + 非捕获闭包 | 1 | imported value |
| `p22_block_escape` | 语法错探针 | 1 | `expected expression`（check 也 1） |
| `p23_ret_from_if` | if 内 return 捕获闭包 | 1 | 明确诊断（原 0xC0000005，2026-12-07 实施后） |
| `p24_fnptr_binding` | 具名函数赋 fn 指针 | 42 | ✅ |
| `p25_fnptr_arg` | 具名函数作实参 | 42 | ✅ |
| `p26_capture_struct` | 捕获闭包进 struct 字段 | 1 | 明确诊断（原 0xC0000005，2026-12-07 实施后） |
| `p27_capture_ret_fn` | 捕获闭包赋 fn 指针返回 | 1 | :86 |
| `p28_capture_loop` | 循环内调用捕获闭包 | 41 | ✅ |
| `q_array_all_named` | 单文件 stdlib `all` + 具名回调 | 1 | imported value |
| `q_array_direct` | 单文件直接 HOF | 1 | unresolved names |
| `q_std_clamp` | 单文件 `std.core.clamp` | 1 | imported value |
| `s01_struct_field_nocap` | struct 字段装非捕获闭包 | 42 | ✅ |
| `s02_array_nocap` | 数组装非捕获闭包 | 42 | ✅ |
| `s03_fnptr_from_return` | 返回函数指针后调用 | 42 | ✅ |
| `s04_fn_value_loop_escape` | 循环内闭包值逃逸 | 1 | 明确诊断（原 0xC0000005，2026-12-07 实施后） |
| `s05_var_nocap` | var 非捕获闭包 | 41 | ✅ |
| `s06_var_alias_cap` | var 别名捕获闭包 | 42 | ✅ |
| `s07_var_cap_noassign` | var 捕获闭包不重赋 | 42 | ✅ |
| `s10_two_let` | 两个 let 闭包 | 42 | ✅ |
| `s11_selfassign` | 自赋值 | 42 | ✅ |
| `s12_var_then_letcall` | var 后 let 调用 | 42 | ✅ |
| `s13_var_switch_samecap` | var 两次赋同捕获闭包 | 42 | ✅ |
| `s14_var_switch_nocall` | var 切换不调用 | 1 | :342 文案 |
| `s15_var_typed` | var 标注后重赋 | 1 | :342 文案 |

项目模式（`proj1`，依赖 `std.array` 的 `dep.qi`）：`any(values, gt)` 具名函数 = 1；`any(values, (x:Int)=>x>2)` 非捕获 = 1；**`any(values, (x:Int)=>x>limit)` 捕获 = 0xC0000005**。

## 附录 B 证据索引（关键 file:line，`35c493ea`）

| 位置 | 事实 |
|---|---|
| `crates/ql-codegen-llvm/src/abi.rs:67` | `Ty::Callable` → `"ptr"`（单字函数指针 ABI） |
| `crates/ql-codegen-llvm/src/abi.rs:130-151` | `is_supported_capture_ty`：仅标量/`String`/`TaskHandle` |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:5675-5700` | `Rvalue::Closure` 渲染；有捕获 → 字面 `"null"`；assert `lowered_body.is_some()` |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:5404-5454` | 通用 prepared indirect call，不判 `repr=="null"` |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:4751-4783`/`:4841`/`:4873`/`:5455` | 其他 indirect call 路径 |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:2532`/`:2659-2671`/`:3088-3122` | cleanup/guard 的 capturing-closure 特化 |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:298`/`:531` | `render_task_spawn` / `qlrt_task_spawn(thunk, env, env_size, out_size, 0)` |
| `crates/ql-codegen-llvm/src/renderer/mod.rs:316` | `go` 只支持具名函数直接调用 |
| `crates/ql-codegen-llvm/src/emitter/closures.rs:75-189` | `prepare_closure`：捕获前置实参 + 特化函数；`:83-88` None → :86 |
| `crates/ql-codegen-llvm/src/emitter/closures.rs:339-344` | `capturing_closure_diagnostic` 的 :342 文案（与 :86 同文） |
| `crates/ql-codegen-llvm/src/emitter/closures.rs:346-460` | 只 stage `Assign` + 空 projections 的 `Rvalue::Closure`；动态位置盲区 |
| `crates/ql-codegen-llvm/src/emitter/closures.rs:754`/`:1073`/`:1100`/`:1129`/`1250`/`1385`/`1511`/`1532` | 控制流/记录/校验/诊断各触点 |
| `crates/ql-codegen-llvm/src/emitter/mod.rs:162` | `qlrt_task_spawn` 声明 |
| `crates/ql-codegen-llvm/src/emitter/mod.rs:4091-4100` | `infer_operand_type` 的 `Rvalue::Closure` 分支 → `:4095` 诊断 |
| `crates/ql-mir/src/lower.rs:2363-2410` | 捕获收集门槛（non-move + `LocalOrigin::Binding` + 非可变）+ `lowered_body` 决定 |
| `crates/ql-mir/src/lower.rs:1194-1220` | `lower_closure_body` / `BodyBuilder::new_closure` |
| `crates/ql-codegen-llvm/src/analysis.rs:2111+` | guard 用的 `supported_direct_local_capturing_closure_locals_for_guard`（同样只 stage assign） |
| `crates/ql-runtime/src/fiber/abi.rs:21` | `qlrt_task_spawn(thunk, env, env_size, out_size, stack_size)` |
| `docs/design/concurrency.md:82`/`:114`/`:134` | C-03 先求值后入队；E-04 环境复制进任务帧；T-05 结果 drop 归属 |
| `docs/design/destructors.md` §七/§八/§九 | String 纯位模式、`impl Drop` 失去复制语义、M6 分期 |
| `docs/design/ownership.md` | 无隐式 move；值复制语义 |
| `docs/design/syntax.md:578-585`/`:608-620` | 函数类型已实现；`move` 闭包「已实现」与实测不符（§2.5） |
| `docs/design/ergonomics-mechanisms.md:288-349` | M5 缺口审计（`cLocal*`/`cDirect`、fat pointer 草图、触点表、3–5 周、Send/Sync、回归矩阵） |
| `docs/design/trait-mechanism.md` | RFC 体例与验收层定义来源 |
| `docs/roadmap/current-supported-surface.md:206`/`:275`/`:291-293` | S5.4 函数值/跨包值 lowering 现状 |

## 12. 实施记录（2026-12-07，`m5-closure-p0`）

- **P0 止血**：`renderer/mod.rs` 在间接调用目标 `repr == "null"` 时给 unsupported 诊断（不再 `call null`）；捕获闭包值用于非特化用途时同样给诊断。`emitter/closures.rs` 的暂存白名单从「`Assign` 到无投影局部」扩为「任意 `Rvalue::Closure` 起始的直接调用根」（含字面量直接作 callee、作实参、作聚合元素），`analysis.rs` 的 guard 版白名单同步扩展。
- **P1① 立即调用**：`((x: Int) => x + n)(37)` = 42；`renderer/mod.rs` 的 `Assign` 在构建期完成捕获闭包特化时跳过为闭包值本身写 store。
- **D3 捕获参数**：`ClosureDecl.capture_binding_locals: Vec<HirLocalId>` 升级为 `capture_bindings: Vec<CaptureBinding>`（`Local(HirLocalId)` / `Param { index, name, span }`）；MIR 为被捕获参数分配 `LocalOrigin::CapturedParam` 并登记 `param_capture_locals`；`p05_cap_param` 由 exit 1 变 42。零 C ABI 变化（`Ty::Callable` 仍是单字 `ptr`，S5.4 函数指针/FFI 行为不变）。
- **复测**：44 探针矩阵（`target/m5impl/probe-matrix-after.txt`）对基线逐行 diff 仅 7 行变化：`p04` 0xC0000005→42、`p05` 1→42、`p08`/`p18`/`p23`/`p26`/`s04` 0xC0000005→1（明确诊断），其余 37 行不变。`cargo test --workspace --no-fail-fast` 在更新 9 个受影响的测试目标（IR 金样 2 个、`callable_values` 4 条断言、`cleanup` 与 `ql-driver` 各 1 条诊断断言）后 0 failed。
- **未做**：P1②（同函数 `g(f)` 特化）、P2 栈环境 fat closure、P3 堆环境（排期按 §6）。
