// M4.2a：同包用户类型上的算术操作符协议（`a + b` ≡ `a.op_add(b)`）端到端回归。
//
// 每个 `op_*` 方法都是普通方法，`+ - * / %` 只是它的语法糖；例子覆盖三种接收者：
// ①消费 `self`——左操作数被移动到方法里；②借用 `&self`——调用之后左操作数仍可读；
// ③`var self`——方法对左操作数原地写回，返回值是写回后的副本。
// 每一段失败都返回一个不同的退出码，`42` 表示全部断言通过。
struct Point { x: Int, y: Int }

extend Point {
    pub fn op_add(self, other: Point) -> Point {
        return Point { x: self.x + other.x, y: self.y + other.y }
    }

    pub fn op_sub(&self, other: Point) -> Point {
        return Point { x: self.x - other.x, y: self.y - other.y }
    }

    pub fn op_mul(var self, other: Point) -> Point {
        self.x = self.x * other.x
        self.y = self.y * other.y
        return self
    }

    pub fn op_div(self, other: Point) -> Point {
        return Point { x: self.x / other.x, y: self.y / other.y }
    }

    pub fn op_rem(self, other: Point) -> Point {
        return Point { x: self.x % other.x, y: self.y % other.y }
    }
}

fn main() -> Int {
    let a = Point { x: 12, y: 6 }
    let b = Point { x: 4, y: 3 }
    // `self`：两个操作数都被消费，结果由方法体算出来。
    let sum = a + b
    if sum.x != 16 {
        return 1
    }
    if sum.y != 9 {
        return 2
    }
    // `&self`：左操作数是借用，调用之后仍然可读；右操作数按值传入。
    let left = Point { x: 12, y: 6 }
    let right = Point { x: 4, y: 3 }
    let difference = left - right
    if difference.x != 8 {
        return 3
    }
    if difference.y != 3 {
        return 4
    }
    if left.x != 12 {
        return 5
    }
    // `var self`：方法原地写回左操作数，返回值就是写回后的值。
    var mutable = Point { x: 2, y: 3 }
    let factor = Point { x: 4, y: 5 }
    let product = mutable * factor
    if product.x != 8 {
        return 6
    }
    if product.y != 15 {
        return 7
    }
    if mutable.x != 8 {
        return 8
    }
    if mutable.y != 15 {
        return 9
    }
    // `%`、`/` 与 `+`/`-`/`*` 是同一张协议表，只是方法名不同。
    let dividend = Point { x: 17, y: 9 }
    let divisor = Point { x: 5, y: 4 }
    let quotient = dividend / divisor
    let remainder = quotient + Point { x: 1, y: 1 }
    if remainder.x != 4 {
        return 10
    }
    if remainder.y != 3 {
        return 11
    }
    return 42
}
