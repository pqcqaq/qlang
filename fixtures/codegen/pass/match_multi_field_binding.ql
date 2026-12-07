struct Point { x: Int, y: Int }
struct Triple { a: Int, b: Int, c: Int }
struct Segment { head: Point, tail: Point }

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

fn main() -> Int {
    let p: Point = Point { x: 1, y: 2 }
    let Point { x: a, y: b } = p
    if a * 10 + b != 12 { return 1 }
    if sum_fields(p) != 3 { return 2 }
    if sum_three(Triple { a: 1, b: 2, c: 3 }) != 123 { return 3 }
    let s: Segment = Segment { head: Point { x: 1, y: 2 }, tail: Point { x: 3, y: 4 } }
    if sum_segment(s) != 37 { return 4 }
    if area(Shape.Rect(6, 7)) != 42 { return 5 }
    return 42
}
