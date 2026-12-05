fn worker(value: Int) -> Int {
    return value
}

fn make_batches(base: Int) -> [(Task[Int], Task[Int]); 1] {
    return [(go worker(base), go worker(base + 2))]
}

fn main() -> Int {
    let batches = make_batches(20)
    var total = 0
    for __task in batches[0] { let value = __task.join();
        total = total + value
    }
    return total
}
