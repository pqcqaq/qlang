// M2-S2：泛型 `impl` 块（`impl[T] Named for Pair[T]`）未重述的 trait 默认方法
// 由 CLI forwarder 复制成泛型 `extend [T] Pair[T]` 块，按「方法名 + 实例化接收
// 者类型」在 build 期落到该实例的副本，副本体里对其它默认方法的调用同样直调。
// 具体类型直调（`ints.label()` / `ints.twice()`）与 bound 调用（`shout(flags)`，
// T 实例化为 Pair[Bool]）都必须命中 `Pair[Int]` / `Pair[Bool]` 各自的副本，
// 且层层 default 链（`twice → label → name`）都可用。
trait Named {
    fn name(self) -> Int
    fn label(self) -> Int { return self.name() + 1 }
    fn twice(self) -> Int { return self.label() * 2 }
}

struct Pair[T] { value: T }

impl[T] Named for Pair[T] {
    fn name(self) -> Int { return 20 }
}

fn shout[T: Named](value: T) -> Int {
    return value.twice()
}

fn main() -> Int {
    let ints: Pair[Int] = Pair { value: 1 }
    let flags: Pair[Bool] = Pair { value: true }

    // 具体接收者直调：label = 20 + 1，twice = label * 2。
    if ints.label() != 21 {
        return 1
    }
    if ints.twice() != 42 {
        return 2
    }

    // bound 调用：接收者实例化为 Pair[Bool]，仍落到同名副本。
    if shout(flags) != 42 {
        return 3
    }

    return 42
}
