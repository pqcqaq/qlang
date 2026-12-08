// `&mut self` 借的是调用方的 place：搬走带析构的字段会让调用方仍按整值析构，同一块资源
// 被释放两次；这部分搬出与整值搬出同族，只是搬走的是其中一块。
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
    fn unwrap(&mut self) -> Int {
        let taken: Inner = self.inner
        return taken.tag
    }
}

fn main() -> Int {
    var owner: Owner = Owner { inner: Inner { tag: 1 } }
    return owner.unwrap()
}