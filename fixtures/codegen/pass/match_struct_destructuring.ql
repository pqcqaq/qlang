struct Point {
    x: Int,
    y: Int,
}

fn classify(point: Point) -> Int {
    return match point {
        Point { x: 0, y } => y,
        Point { x: 1, y: 2 } => 12,
        _ => 0 - 1,
    }
}

fn main() -> Int {
    let origin = Point { x: 0, y: 7 }
    let unit = Point { x: 1, y: 2 }
    let other = Point { x: 5, y: 5 }
    return classify(origin) + classify(unit) + classify(other)
}
