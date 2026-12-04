struct Point {
    x: Int,
    y: Int,
}

struct Label {
    text: String,
    point: Point,
}

enum Shape {
    Dot,
    Circle(Int),
    Pair(Int, Int),
}

fn main() -> Int {
    let first: Point = Point { x: 1, y: 2 }
    let second: Point = Point { x: 1, y: 2 }
    let other: Point = Point { x: 1, y: 3 }
    if first == second {
        return 1
    }
    if first != other {
        return 2
    }

    let left_array: [Int; 2] = [1, 2]
    let right_array: [Int; 2] = [1, 2]
    if !(left_array == right_array) {
        return 3
    }

    let left_pair: (Int, Bool) = (1, true)
    let right_pair: (Int, Bool) = (1, true)
    if left_pair != right_pair {
        return 4
    }

    let left_label: Label = Label { text: "hello", point: first }
    let right_label: Label = Label { text: "hello", point: second }
    if !(left_label == right_label) {
        return 5
    }

    let left_shape: Shape = Shape.Circle(5)
    let right_shape: Shape = Shape.Circle(5)
    if left_shape != right_shape {
        return 6
    }
    let unit_shape: Shape = Shape.Dot
    if !(unit_shape == unit_shape) {
        return 7
    }

    return 0
}
