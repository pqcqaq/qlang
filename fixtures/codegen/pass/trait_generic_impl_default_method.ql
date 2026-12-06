// M2-S2：泛型 `impl` 块未重述的 trait 默认方法由 CLI forwarder 复制成泛型
// `extend [T] Pair[T]` 块。bound 调用与具体类型上的调用都按「方法名 + 实例化
// 接收者类型」在 build 期落到该实例的副本（`__inst_Int` / `__inst_Bool`），
// 副本体里的 `self.name()` 也是直接调用：无 vtable、无间接调用。
trait Named {
    fn name(self) -> Int
    fn label(self) -> Int { return self.name() + 1 }
}

struct Pair[T] { value: T }

impl[T] Named for Pair[T] {
    fn name(self) -> Int { return 1 }
}

fn shout[T: Named](value: T) -> Int {
    return value.label()
}

fn main() -> Int {
    let numbers: Pair[Int] = Pair { value: 1 }
    let flags: Pair[Bool] = Pair { value: true }
    return numbers.label() + shout(flags)
}
