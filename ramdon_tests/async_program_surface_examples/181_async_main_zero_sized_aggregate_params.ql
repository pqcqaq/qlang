struct Wrap {
    values: [Int; 0],
}

fn worker(values: [Int; 0], wrap: Wrap, nested: [[Int; 0]; 1]) -> Int {
    return 7
}

fn main() -> Int {
    let first = worker([], Wrap { values: [] }, [[]])

    let task = go worker([], Wrap { values: [] }, [[]])
    let second = task.join()

    return first + second
}
