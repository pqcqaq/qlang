// M4.2a：`a + b` 在左右同型的用户具名类型上等价于 `a.op_add(b)`。
//
// 这个 fixture 钉 IR 形状：`Point + Point` 不走整数加，而是一次普通方法
// 调用 —— 接收者按 `self`（移动）传入，右操作数是唯一的位置实参，返回值是
// 方法声明的 `Point`。后端只看到 `Rvalue::Call`，没有新的 Rvalue 类别。
// 两条表达式分别覆盖「函数参数传来的左操作数」和「右操作数是结构体字面量
// 临时值」两种接收者形状。
struct Point { x: Int, y: Int }

extend Point {
    pub fn op_add(self, other: Point) -> Point {
        return Point { x: self.x + other.x, y: self.y + other.y }
    }
}

fn add_points(a: Point, b: Point) -> Point {
    return a + b
}

fn main() -> Int {
    let a = Point { x: 1, y: 2 }
    let b = Point { x: 3, y: 4 }
    let sum = add_points(a, b)
    let more = Point { x: 5, y: 6 } + Point { x: 7, y: 8 }
    return sum.x + more.y
}
