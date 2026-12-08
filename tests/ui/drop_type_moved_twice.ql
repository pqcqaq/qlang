// 有 `Drop` 的类型不可复制：同一份所有权被按值用两次，第二次必须报 used after move。
struct Leaf {
    value: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        return
    }
}

fn consume(value: Leaf) -> Int {
    return value.value
}

fn main() -> Int {
    let a = Leaf { value: 1 }
    let b = a
    let c = a
    let n = consume(b)
    let m = consume(b)
    return n + m
}
