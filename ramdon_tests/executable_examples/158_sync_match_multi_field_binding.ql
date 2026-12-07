// A `match` over a struct, tuple or array scrutinee has a single shape, so an
// unguarded pattern that destructures every field is total and ends the arm
// chain. Typing that as a diverging statement (rather than `Void`) is what lets
// MIR lower the `match` without a destination temporary: before the fix the
// backend reported `could not infer LLVM type for MIR local`.
//
// Every `match` below binds more than one field at once: a two-field struct
// (`Point { x, y }`), three fields (`Triple { a, b, c }`), one field of a nested
// struct (`Segment { head: Point { .. }, tail: Point { .. } }`), a two-field
// tuple-struct enum variant (`Shape.Rect(w, h)`) and a two-field `let`
// destructuring pattern.
//
// Ownership follows the binding: a `match` arm that moved a field with a
// destructor out of the scrutinee is rejected by the borrow checker (the MIR
// copies the scrutinee first, so the binding would own a second copy), while
// `let` destructuring transfers the fields by value and their destructors run
// exactly once each (`DROPS = 1 + 2 = 3`).
//
// main: a*10+b = 12, sum_fields = 3, sum_three = 123, sum_segment = 37,
// area(Rect(6, 7)) = 42, destructure_by_let = 12, minus DROPS 3, minus 184 -> 42.
static DROPS: Int = 0

struct Token {
    id: Int,
}

impl Drop for Token {
    fn drop(move self) -> Void {
        DROPS = DROPS + self.id
        return
    }
}

struct Point {
    x: Int,
    y: Int,
}

struct Triple {
    a: Int,
    b: Int,
    c: Int,
}

struct Segment {
    head: Point,
    tail: Point,
}

struct Pair {
    left: Token,
    right: Token,
}

enum Shape {
    Rect(Int, Int),
    Dot,
}

fn sum_fields(p: Point) -> Int {
    match p {
        Point { x, y } => {
            return x + y
        }
    }
    return 0
}

fn sum_three(t: Triple) -> Int {
    match t {
        Triple { a, b, c } => {
            return a * 100 + b * 10 + c
        }
    }
    return 0
}

fn sum_segment(s: Segment) -> Int {
    match s {
        Segment { head: Point { x: hx, y: hy }, tail: Point { x: tx, y: ty } } => {
            return (hx + hy) * 10 + tx + ty
        }
    }
    return 0
}

fn area(shape: Shape) -> Int {
    return match shape {
        Shape.Rect(w, h) => w * h,
        Shape.Dot => 0,
    }
}

fn destructure_by_let(pair: Pair) -> Int {
    let Pair { left, right } = pair
    return left.id * 10 + right.id
}

fn main() -> Int {
    let p: Point = Point { x: 1, y: 2 }
    let q: Point = Point { x: 1, y: 2 }
    let Point { x: a, y: b } = p
    let s: Segment = Segment { head: Point { x: 1, y: 2 }, tail: Point { x: 3, y: 4 } }
    let pair: Pair = Pair { left: Token { id: 1 }, right: Token { id: 2 } }
    let total: Int = a * 10 + b
        + sum_fields(q)
        + sum_three(Triple { a: 1, b: 2, c: 3 })
        + sum_segment(s)
        + area(Shape.Rect(6, 7))
        + destructure_by_let(pair)
    return total - DROPS - 184
}
