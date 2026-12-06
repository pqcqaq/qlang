// `&self` 是调用方那个值的借用；把 `self` 整值返回等于复制出第二个所有者，而调用方
// 仍然拥有并析构原件，同一块资源会被析构两次。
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
    fn escape(&self) -> Owner {
        return self
    }
}

fn main() -> Int {
    let owner = Owner { inner: Inner { tag: 1 } }
    let copy = owner.escape()
    return copy.inner.tag
}