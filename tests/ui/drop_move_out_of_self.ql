// `move self` 接收者只把"整值"的所有权转进来一次；从 self 身上搬走一个带析构的
// 字段，会让 self 的析构器在作用域出口对着一个已经被搬空的洞跑一次、被搬出去的
// 那个字段再析构一次——同一块资源被释放两次。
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
    fn unwrap_inner(move self) -> Inner {
        let taken: Inner = self.inner
        return taken
    }
}

fn main() -> Int {
    let owner = Owner { inner: Inner { tag: 1 } }
    let inner = owner.unwrap_inner()
    return inner.tag
}
