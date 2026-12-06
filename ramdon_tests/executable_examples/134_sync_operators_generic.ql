// M4.2a：泛型接收者上的操作符协议（同包）端到端回归。
//
// `extend [T] Pair[T]` 里声明的 `op_*` 是泛型方法：`Pair[Int] + Pair[Int]` 命中
// 同一个方法体，块泛型 `T` 由接收者的类型参数钉成 `Int`；换成 `Pair[Bool]`、
// `Pair[String]` 就是另一份实例化。例子验证实例化、按值移动与返回类型：
// 泛型方法体只搬运自己的类型参数（`T` 上的算术需要 M5 的约束），所以这里用
// 「交换两半」这种对所有 `T` 都成立的运算。
struct Pair[T] { first: T, second: T }

extend [T] Pair[T] {
    pub fn op_add(self, other: Pair[T]) -> Pair[T] {
        return Pair { first: other.first, second: self.second }
    }

    pub fn op_sub(self, other: Pair[T]) -> Pair[T] {
        return Pair { first: self.first, second: other.second }
    }
}

fn main() -> Int {
    // `Pair[Int]` 实例化：`+` 取右操作数的 first、左操作数的 second。
    let a: Pair[Int] = Pair { first: 1, second: 2 }
    let b: Pair[Int] = Pair { first: 30, second: 40 }
    let swapped: Pair[Int] = a + b
    if swapped.first != 30 {
        return 1
    }
    if swapped.second != 2 {
        return 2
    }
    // 同一份泛型方法在 `Bool` 上重新实例化。
    let p: Pair[Bool] = Pair { first: true, second: false }
    let q: Pair[Bool] = Pair { first: false, second: true }
    let flags: Pair[Bool] = p + q
    if flags.first {
        return 3
    }
    if flags.second {
        return 4
    }
    // `String` 是拥有所有权的类型：字段按值移动，结果仍然是独立的 `String`。
    let left: Pair[String] = Pair { first: "left", second: "right" }
    let right: Pair[String] = Pair { first: "head", second: "tail" }
    let joined: Pair[String] = left + right
    if joined.first != "head" {
        return 5
    }
    if joined.second != "right" {
        return 6
    }
    // `-` 走同一张协议表，只是方法名换成 `op_sub`。
    let m: Pair[Int] = Pair { first: 7, second: 8 }
    let n: Pair[Int] = Pair { first: 70, second: 80 }
    let subtracted: Pair[Int] = m - n
    if subtracted.first != 7 {
        return 7
    }
    if subtracted.second != 80 {
        return 8
    }
    return 42
}
