fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var total = 0
    for __task in (go worker(20), go worker(22)) { let value = __task.join();
        total = total + value
    }
    return total
}
