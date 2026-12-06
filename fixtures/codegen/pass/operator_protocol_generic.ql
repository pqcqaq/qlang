// M4.2a：泛型接收者（`extend [T] Pair[T]`）上的操作符协议。
//
// `Pair[Int] + Pair[Int]` 命中同一个 `op_add`，块泛型 `T` 由接收者的类型
// 参数钉成 `Int`，所以 IR 里只有一份 `Pair[Int]` 的实例化体：一次
// `@...op_add__inst_Int` 调用，返回 `{ i64, i64 }`，没有留着泛型名的返回类型。
// 覆盖「普通函数里的 `a + b`」与「结构体字面量临时值作为接收者」两种形状。
struct Pair[T] { first: T, second: T }

extend [T] Pair[T] {
    pub fn op_add(self, other: Pair[T]) -> Pair[T] {
        return other
    }
}

fn combine(a: Pair[Int], b: Pair[Int]) -> Pair[Int] {
    return a + b
}

fn main() -> Int {
    let a: Pair[Int] = Pair { first: 1, second: 2 }
    let b: Pair[Int] = Pair { first: 30, second: 40 }
    let sum: Pair[Int] = combine(a, b)
    let left: Pair[Int] = Pair { first: 4, second: 5 }
    let right: Pair[Int] = Pair { first: 6, second: 7 }
    let direct: Pair[Int] = left + right
    return sum.first + direct.second
}
