// Struct patterns in match arms: without `..` every field must be listed, so
// `Point { x, y }` binds both fields; with `..` the rest of the fields are
// ignored. Both forms reuse the existing `let` destructuring lowering.
struct Point {
    x: Int,
    y: Int,
}

fn classify_point(point: Point) -> Int {
    return match point {
        Point { x: 0, y: 0 } => 0,
        Point { x, y: 0 } => x,
        Point { x: 0, y } => y,
        Point { x, y } => x * 10 + y,
    }
}

fn main() -> Int {
    let origin = Point { x: 0, y: 0 }
    if classify_point(origin) != 0 {
        return 1
    }
    let on_axis = Point { x: 7, y: 0 }
    if classify_point(on_axis) != 7 {
        return 2
    }
    let on_other_axis = Point { x: 0, y: 5 }
    if classify_point(on_other_axis) != 5 {
        return 3
    }
    let point = Point { x: 4, y: 2 }
    if classify_point(point) != 42 {
        return 4
    }
    return 42
}