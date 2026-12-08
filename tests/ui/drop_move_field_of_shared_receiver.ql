// `&self` 只读借用同一个 place，调用方仍拥有并析构整值。从 self 身上搬走带析构的字段
// 会在借用期间把值拆开，与整值搬出一样违反「借用不转移所有权」。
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
    fn unwrap(&self) -> Int {
        let taken: Inner = self.inner
        return taken.tag
    }
}

fn main() -> Int {
    let owner: Owner = Owner { inner: Inner { tag: 1 } }
    return owner.unwrap()
}