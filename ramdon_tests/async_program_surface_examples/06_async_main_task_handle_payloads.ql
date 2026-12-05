struct Pending {
    task: Task[Int],
    value: Int,
}

fn left() -> Int {
    return 1
}

fn right() -> Int {
    return 2
}

fn tuple_outer() -> (Task[Int], Task[Int]) {
    return (go left(), go right())
}

fn array_outer() -> [Task[Int]; 2] {
    return [go left(), go right()]
}

fn nested_outer() -> [Pending; 2] {
    return [
        Pending { task: go left(), value: 10 },
        Pending { task: go right(), value: 20 },
    ]
}

fn main() -> Int {
    let pair = tuple_outer()
    let first = pair[0].join()
    let second = pair[1].join()

    let tasks = array_outer()
    let third = tasks[0].join()
    let fourth = tasks[1].join()

    let pending = nested_outer()
    let fifth = pending[0].task.join()
    let sixth = pending[1].task.join()

    return first
        + second
        + third
        + fourth
        + fifth
        + sixth
        + pending[0].value
        + pending[1].value
}
