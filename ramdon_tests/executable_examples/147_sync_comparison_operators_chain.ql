// M4.2b: comparison results flow through `if`/`while` and chain with arithmetic.
//
// `(a + b) >= c` resolves `op_add` first (its return type is `Point`), then
// `op_ge` on the sum, and the `Bool` result feeds a condition. The loop keeps
// driving `op_lt` until the receiver reaches the bound, which exercises the
// comparison protocol on a place that is mutated by the arithmetic protocol.
struct Point { x: Int, y: Int }

extend Point {
    pub fn op_add(&self, other: Point) -> Point {
        return Point { x: self.x + other.x, y: self.y + other.y }
    }

    pub fn op_lt(&self, other: Point) -> Bool {
        return self.x < other.x
    }

    pub fn op_ge(&self, other: Point) -> Bool {
        return self.x >= other.x
    }
}

fn main() -> Int {
    let one = Point { x: 1, y: 1 }
    let two = Point { x: 2, y: 2 }
    let four = Point { x: 4, y: 4 }

    let three = one + two
    if three.x != 3 {
        return 1
    }
    if three.y != 3 {
        return 2
    }
    // The result of `one + two` feeds the comparison operator lookup.
    if (one + two) >= four {
        return 3
    }
    if !((one + two) < four) {
        return 4
    }
    // A comparison drives a loop whose body uses the arithmetic protocol.
    var current = one
    var steps = 0
    while current < four {
        current = current + Point { x: 1, y: 1 }
        steps = steps + 1
    }
    if steps != 3 {
        return 5
    }
    if !(current >= four) {
        return 6
    }
    return 42
}
