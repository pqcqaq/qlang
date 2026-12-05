fn worker(value: Int) -> Int {
    return value + 1
}

fn collect() -> Int {
    var total = 0
    for task in [go worker(1), go worker(2)] {
        let value = task.join()
        total = total + value
    }
    return total
}

fn main() -> Int {
    return collect()
}
