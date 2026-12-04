// `==` / `!=` are structural on aggregates: two structs, tuples, fixed arrays
// and enum values are equal when every component is equal, recursively. The
// compiler used to reject this after type checking, so a program could `check`
// and then fail to build.
//
// The shape of the comparison follows the shape of the values: a struct
// compares each declared field in declaration order, an array each element, a
// tuple each item, and an enum first its tag and then the payload of the
// variant both values carry. A `String` field still compares by contents
// (length, then bytes), and a raw-pointer field compares by address. `!=` is
// the negation of that same walk rather than a second one.
//
// main: every comparison below holds, so the eight `if` blocks never return
// and main reaches `return 42`.
struct Point {
    x: Int,
    y: Int,
}

struct Label {
    text: String,
    origin: Point,
}

enum Shape {
    Dot,
    Circle(Int),
    Rect(Int, Int),
}

fn main() -> Int {
    let first: Point = Point { x: 1, y: 2 }
    let second: Point = Point { x: 1, y: 2 }
    let third: Point = Point { x: 1, y: 3 }
    if !(first == second) {
        return 1
    }
    if first == third {
        return 2
    }
    if !(first != third) {
        return 3
    }

    let left_array: [Int; 3] = [1, 2, 3]
    let right_array: [Int; 3] = [1, 2, 3]
    let other_array: [Int; 3] = [1, 2, 4]
    if !(left_array == right_array) {
        return 4
    }
    if left_array == other_array {
        return 5
    }

    let left_tuple: (Int, Bool, Int) = (7, true, 8)
    let right_tuple: (Int, Bool, Int) = (7, true, 8)
    let other_tuple: (Int, Bool, Int) = (7, false, 8)
    if !(left_tuple == right_tuple) {
        return 6
    }
    if !(left_tuple != other_tuple) {
        return 7
    }

    let left_label: Label = Label { text: "hello", origin: first }
    let right_label: Label = Label { text: "hello", origin: second }
    let other_label: Label = Label { text: "world", origin: second }
    if !(left_label == right_label) {
        return 8
    }
    if left_label == other_label {
        return 9
    }

    let left_circle: Shape = Shape.Circle(5)
    let right_circle: Shape = Shape.Circle(5)
    let other_circle: Shape = Shape.Circle(6)
    let dot: Shape = Shape.Dot
    let other_dot: Shape = Shape.Dot
    let rect: Shape = Shape.Rect(3, 4)
    if !(left_circle == right_circle) {
        return 10
    }
    if !(left_circle != other_circle) {
        return 11
    }
    if left_circle == dot {
        return 12
    }
    if !(dot == other_dot) {
        return 13
    }
    if !(rect != dot) {
        return 14
    }

    return 42
}
