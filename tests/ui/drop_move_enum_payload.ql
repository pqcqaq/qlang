// 枚举值按值匹配时，payload 仍然属于这个枚举值；用绑定模式把 payload 搬进一个新
// 局部变量，枚举值的析构器和这个局部变量的析构器都会认为资源归自己，同一份资源
// 被释放两次。所以带析构的 payload 只能整值匹配（`Variant(_)`）或改用借用。
struct Buffer {
    tag: Int,
}

impl Drop for Buffer {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

enum Slot {
    Full(Buffer),
    Empty,
}

fn take_full(slot: Slot) -> Int {
    return match slot {
        Slot.Full(buffer) => buffer.tag,
        Slot.Empty => 0,
    }
}

fn main() -> Int {
    return take_full(Slot.Full(Buffer { tag: 1 }))
}
