# Callable 值表示（P2a spike）

**状态**：已落地（P2a 表示切片）｜**基线**：main `1de95659`（2026-12-07）｜**依据**：`target/p2b/plan.md` §三–§五、`target/p2b/report.md`

## 决策

1. **值表示**：`Ty::Callable` 的 LLVM 表示从 `ptr` 改为 `{ ptr code, ptr env }`（两个指针字，宿主 16B）。`code` 是 env-first 的 thunk / 适配器，`env` 是堆上的捕获块，`null` 表示无捕获。理由：单字裸指针无法区分「具名函数/无捕获闭包」与「带 env 的捕获闭包」，靠指针 tag 或运行时分支会把不变量散进字段布局、返回值与调试；两字聚合与既有的 `String = { ptr, i64 }` 同构，参数/返回值/字段/数组/元组的布局、GEP、copy 机制全部复用，表示层只改一处。
2. **env 归属与生命周期**：env 由 codegen 直接用 libc `@malloc`/`@free`（零新增 C ABI 符号），布局 = 捕获值按序、各自对齐的裸缓冲；捕获按**按位复制**进 env（非 `move` 闭包的捕获是借用语义，闭包体不析构捕获），因此 env 的析构只是 `free(env)`，`free(null)` 是 no-op 所以无捕获闭包零分配、零释放。闭包值 **affine**：`needs_drop(Ty::Callable) = true`，沿用既有的 per-local drop flag + cleanup 机制（move 清 flag），在 `render_field_drops` 新增 `Ty::Callable` 臂 `free(env)` 接管生命周期。理由：栈 env 需要跨函数逃逸证明（本轮不做），引用计数要插桩所有复制点（漏一处即 double free）；affine + 出口 free 是唯一能在没有 borrowck 逃逸判定的前提下令内存安全成立的方案。
3. **调用约定**：单约定 **env-first**，无运行时分支。经值发起的间接调用一律 `extractvalue` 取 `code`/`env` 后 `call {ret} %code(ptr %env, args...)`；具名函数作值与无捕获闭包作值编译期生成并缓存 thunk（忽略 env，直接 `call @sym(args...)`）；捕获闭包生成 env-first 适配 thunk（按 env 布局 GEP+load 出捕获，再以「捕获…参数…」形式调闭包体）。既有 m5「直接调用特化」（捕获作前置实参、零分配）路径原样保留，它不经过值表示。理由：拒绝「env==null 时用裸指针签名」的双约定 —— 省 thunk，但每次间接调用多一条分支，且隐藏不变量。
4. **本轮边界（不支持即保持现有诊断）**：不做逃逸扩展 —— borrowck 的逃逸诊断不变、不接 `ClosureFacts` 做判定；`move` 闭包、可变捕获、闭包捕闭包、`go` + 捕获闭包、跨包捕获闭包值、闭包 ↔ C 函数指针互转仍然拒绝。`.qi` 格式不变（callable 的接口文本是 `(A) -> B`，不含布局），C ABI 符号零增改。理由：表示改动传染面最大，先只改表示、全量回归绿了再放开语义（plan §五、§六 Go/No-Go 条件①）。

## 与 P2b/P3 的接口

- 逃逸放开（返回/实参/字段/数组）只需让既有 codegen 接受捕获闭包值 + 在 borrowck 消费 `ClosureFacts`；本轮的 env 布局、thunk 生成、free 臂可直接复用。
- `move` 捕获与 owning 捕获（`String`/`Drop` 聚合）需要 env 内字段析构（M6 glue）与所有权 P2，故 `is_p2_capture_ty` 在 P2b 才放宽；本轮 env 捕获类型沿用 `is_supported_capture_ty` 的既有集合。

## 边界：callable 形参跨越 C ABI 与跨包 bridge

`(A) -> B` 在 QL 内部是 16B 聚合，但 C 侧（运行时 `qlrt_*`、用户 `extern "c"` 声明）只接受 8B 裸函数指针。两条规则：

1. **用户/运行时 `extern "c"` 声明**：`FunctionSignature::is_foreign_declaration = declaration && abi=="c" && !name.starts_with("__ql_bridge_")`。命中时形参降为裸 `ptr`，调用点用 `render_c_fn_pointer_argument` 处理，分两种：
   - **编译期能确定 code 符号**（具名函数 / 无捕获闭包常量）：生成 C 约定适配器 `@<thunk>__c_abi`（体内 `call @code(ptr null, args...)`），8B 裸指针直接交给 C。
   - **code 来自运行期载入**（局部变量/形参——P2a 的跨包转发正是这种）：非捕获 callable 的 `env` 恒为 `null`，把 `{ code, env }` 暂存到模块级 `internal global { ptr, ptr }` 槽位，再交给一个 `internal` C 约定 trampoline：trampoline 从槽位 `load` 出 code/env，检查 `env == null`（非 null 走 `llvm.trap()`，不把捕获值静默带过边界），否则以 `null` env 调 env-first thunk。槽位与 trampoline 按转换点独立分配，同一调用点的多个可调用实参互不覆盖。这是 P2a.1 的最小可用方案：C 函数体只传一个实参、不读第二个字，16B 聚合会破坏寄存器/栈约定；而 env 的存储位置/生命周期管理（含异步回调）仍属于 P2b `to_raw_fn_ptr` 边界固化。
   - **捕获型 callable**：不跨 C 边界。捕获闭包作为值传给别的函数在更早阶段就被「capturing closures can only be called directly inside the function that defines them」拒绝；codegen 对捕获常量 repr 再报一道诊断兜底。理由：env 必须随 callable 值走完生命周期，8B C 指针没有位置携带它。
2. **跨包 bridge 声明**：`ql-cli` 为依赖公开函数生成的 `extern "c" fn __ql_bridge_<pkg>_<name>(...)` 是伪 `extern "c"` —— 依赖包静态库由 QL 自己编译、按 QL ABI 传 16B 聚合，因此不参与上面的降级（名字前缀 `__ql_bridge_` 排除）。理由：bridge 声明与依赖端定义必须逐字一致；若把 bridge 形参降成 8B，跨包往返会读错 env（实测 01 形状 exit 1，修复后 exit 42）。

