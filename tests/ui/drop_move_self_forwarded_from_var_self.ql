// `var self` 是调用方那个值的原地借用，而不是把值搬进了方法；在方法体里把接收者
// 转发给一个 `move self` 方法，callee 会析构一次，调用方在作用域出口再析构一次，
// 同一块资源被释放两次。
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
    fn take(move self) -> Int {
        return self.inner.tag
    }
    fn forward(var self) -> Int {
        return self.take()
    }
}

fn main() -> Int {
    var owner = Owner { inner: Inner { tag: 1 } }
    return owner.forward()
}