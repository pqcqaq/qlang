fn worker(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    let task = go worker(41)
    return task.join()
}
