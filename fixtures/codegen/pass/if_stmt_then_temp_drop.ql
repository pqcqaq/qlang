// M6c：语句位置、无 else 的 `if`，then 分支尾调用产生的临时值必须在 then
// 块自己的 scope exit 析构。
//
// 修复前这条形状走 lower_expr_into_target 的"值路径"：then 尾 `Item` 被写
// 进外层表达式语句的临时槽，由外层丢弃；但无 else 时只有一个分支给这个槽
// 存过值，join 之后无法无条件析构，于是外层丢弃被跳过，`make_item()` 的
// `Item` 从不析构（探针期望 7 次、实际 0）。修复后 then 块尾需要析构时，
// 语句位置的 if 改走 per-branch 降级，MIR 里能看到 then 块尾的 drop glue。
//
// 第二个 `if` 是反向对照：then 尾是普通 `Int` 调用，不需要析构，仍走值路径
// （这条语句的 MIR/IR 形状不因修复改变）。
//
// 有 else 的 if / `let _ = ...` / 块尾临时值已由 discard_statement_drop.ql
// 覆盖，本 fixture 只覆盖缺口形状。

struct Item {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
}

impl Drop for Item {
    fn drop(move self) -> Void {
        let _ = release(self.tag)
        return
    }
}

fn make_item() -> Item {
    return Item { tag: 7 }
}

fn measure() -> Int {
    return 7
}

fn main() -> Int {
    let flag: Int = 1
    if flag == 1 {
        make_item()
    }
    if flag == 1 {
        measure()
    }
    return 0
}
