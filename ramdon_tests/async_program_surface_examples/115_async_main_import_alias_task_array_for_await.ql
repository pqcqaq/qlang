use make_handle as run

fn make_handle(value: Int) -> Task[Int] {
    return go worker(value)
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var total = 0
    for __task in [run(value: 20), run(value: 22)] { let value = __task.join();
        total = total + value
    }
    return total
}
