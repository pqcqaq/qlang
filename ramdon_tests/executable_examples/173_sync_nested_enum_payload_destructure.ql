// Nested patterns descend recursively: an enum payload that is itself a struct
// or a tuple is destructured in one arm. This reuses the payload lowering that
// already handled enum variants, so no new pattern kind reaches MIR.
struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Dot,
    Segment(Point, Point),
    Pair((Int, Int), Int),
}

fn measure(shape: Shape) -> Int {
    return match shape {
        Shape.Dot => 0,
        Shape.Segment(Point { x: x1, y: y1 }, Point { x: x2, y: y2 }) => {
            let dx = x2 - x1
            let dy = y2 - y1
            dx * dx + dy * dy
        }
        Shape.Pair((left, right), scale) => (left + right) * scale,
    }
}

fn main() -> Int {
    if measure(Shape.Dot) != 0 {
        return 1
    }
    let segment = Shape.Segment(Point { x: 0, y: 0 }, Point { x: 3, y: 4 })
    if measure(segment) != 25 {
        return 2
    }
    let pair = Shape.Pair((1, 2), 10)
    if measure(pair) != 30 {
        return 3
    }
    return 42
}