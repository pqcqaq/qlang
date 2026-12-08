fn pick(value: Int) -> Int {
    return value + 1
}

fn pick(value: Bool) -> Int {
    return 2
}

fn pick[T](value: T) -> Int {
    return 3
}

fn max(left: Int, right: Int) -> Int {
    if left > right {
        return left
    }
    return right
}

fn max[N](values: [Int; N]) -> Int {
    var largest: Int = values[0]
    for value in values {
        if value > largest {
            largest = value
        }
    }
    return largest
}

// 成功路径返回 42（可执行示例把退出码当作语义结果的约定，见
// `crates/ql-cli/tests/executable_examples.rs`）：每个分派检查失败时返回各自
// 的非 0 值，成功再做一次总和校验后返回 42。失败值绝不复用被检查的 0，否则
// 一次空操作（例如重载分派整体返回 0）会恰好被当成成功。
fn main() -> Int {
    let scaled = pick(40)
    if scaled != 41 {
        return 1
    }
    let flagged = pick(true)
    if flagged != 2 {
        return 2
    }
    let wider = max(3, 8)
    if wider != 8 {
        return 3
    }
    let widest = max([3, 9, 4])
    if widest != 9 {
        return 4
    }
    let total = scaled + flagged + wider + widest - 60
    if total != 0 {
        return 5
    }
    return 42
}
