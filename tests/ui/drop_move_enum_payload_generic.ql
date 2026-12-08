// 泛型枚举的 payload 搬出同样被拒：`Wrap[Buffer]` 实例化后 payload 是带析构的
// `Buffer`，用绑定模式搬进新局部会让枚举值和局部变量都认为资源归自己。
struct Buffer {
    tag: Int,
}

impl Drop for Buffer {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

enum Wrap[T] {
    Held(T),
    Blank,
}

fn take_held(wrapper: Wrap[Buffer]) -> Int {
    return match wrapper {
        Wrap.Held(buffer) => buffer.tag,
        Wrap.Blank => 0,
    }
}

fn main() -> Int {
    return take_held(Wrap.Held(Buffer { tag: 1 }))
}