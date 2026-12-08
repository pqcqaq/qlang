// M6c：语句位置、无 else 的 `if`，then 分支尾表达式产生的临时值必须析构。
//
// 缺口（2026-12-08 实测，来源 p2enum 复核「P2 剩余项」）：MIR lowering 把
// 语句位置的无 else `if` 当成一条普通表达式语句降级，then 分支的尾表达式被
// 写进外层表达式语句的临时槽、由外层丢弃；但外层值目标在 else 路径上保持
// "未初始化"，join 后无法安全地统一析构，于是这条路径根本没有为 then 块尾
// 临时值注册丢弃。实测 `if flag == 1 { make(sink) }`：`Leaf` 析构计数期望 7、
// 实际 0。同一根因也命中函数体尾的隐式 Void `if`（走 lower_expr_into_target）。
// 有 else 的 if、`let _ = make(sink)`、块尾 `make(sink)` 的对照形状各为 7，
// 所以问题只在"无 else + 语句位置/体尾"这一条路径。
//
// 修复（crates/ql-mir/src/lower.rs）：then 块尾确实需要析构时，无 else 的 if
// 改走 per-branch 降级——then 块自己的 scope exit 负责析构其尾临时值；then 尾
// 不需要析构时仍走原来的值路径，既有 MIR/IR 不变。表达式位 if 的值被使用时
// 不经过这条语句路径，不会被提前析构。
//
// 本例子同时盯两种形状（各被走到一次，两条断言都要求恰好 1 次析构）：
//   1. 语句位置的 `if flag == 1 { make(sink) }`；
//   2. 函数体尾的隐式 Void `if flag == 1 { make(sink) }`。
// 漏析构 → 0；重复析构 → 2。退出码 42 是唯一成功通道。

struct Leaf {
    sink: *mut Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded + 1 }
        return
    }
}

fn make(sink: *mut Int) -> Leaf {
    return Leaf { sink: sink }
}

fn statement_if(sink: *mut Int) -> Void {
    let flag: Int = 1
    if flag == 1 {
        make(sink)
    }
    return
}

fn body_tail_if(sink: *mut Int) -> Void {
    let flag: Int = 1
    if flag == 1 {
        make(sink)
    }
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    statement_if(sink)
    if log != 1 {
        return 1
    }

    var tail_log: Int = 0
    let tail_sink: *mut Int = unsafe { &tail_log }
    body_tail_if(tail_sink)
    if tail_log != 1 {
        return 2
    }
    return 42
}
