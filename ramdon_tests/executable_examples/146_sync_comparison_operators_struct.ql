// M4.2b: comparison operator protocol on a local struct (`a < b` == `a.op_lt(b)`).
//
// The four comparison methods all return `Bool`; the checker requires it because
// the result is consumed as a condition. `&self` receivers keep both operands
// readable after the comparison. Each failed assertion returns a distinct exit
// code, and 42 means every ordering observation was the expected one.
struct Point { x: Int, y: Int }

extend Point {
    pub fn op_lt(&self, other: Point) -> Bool {
        return self.x < other.x
    }

    pub fn op_le(&self, other: Point) -> Bool {
        return self.x <= other.x
    }

    pub fn op_gt(&self, other: Point) -> Bool {
        return self.x > other.x
    }

    pub fn op_ge(&self, other: Point) -> Bool {
        return self.x >= other.x
    }
}

fn main() -> Int {
    let low = Point { x: 1, y: 2 }
    let high = Point { x: 3, y: 4 }
    let equal = Point { x: 3, y: 9 }

    let less: Bool = low < high
    if !less {
        return 1
    }
    let less_equal: Bool = low <= high
    if !less_equal {
        return 2
    }
    // Equal `x` is not `<`, but it is `<=` and `>=`.
    let equal_less: Bool = equal < high
    if equal_less {
        return 3
    }
    let equal_less_equal: Bool = equal <= high
    if !equal_less_equal {
        return 4
    }
    let greater: Bool = high > low
    if !greater {
        return 5
    }
    let equal_greater_equal: Bool = equal >= high
    if !equal_greater_equal {
        return 6
    }
    // `&self` receivers: the operands are still readable after each comparison.
    if low.x != 1 {
        return 7
    }
    if high.y != 4 {
        return 8
    }
    return 42
}
