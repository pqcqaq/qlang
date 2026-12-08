// `var self` 是调用方那个值的原地借用：调用点没有交出这块字段的所有权，作用域出口
// 仍按整值析构。所以从 self 身上搬走一个带析构的字段和整值搬出一样不成立。
struct Inner {
    tag: Int,
}

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

struct Owner {
    inner: Inner,
}

impl Owner {
    fn unwrap(var self) -> Int {
        let taken: Inner = self.inner
        return taken.tag
    }
}

fn main() -> Int {
    var owner: Owner = Owner { inner: Inner { tag: 1 } }
    return owner.unwrap()
}