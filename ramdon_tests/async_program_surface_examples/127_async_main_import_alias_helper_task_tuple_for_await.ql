use make_tasks as schedule

fn worker(value: Int) -> Int {
    return value
}

fn make_tasks(base: Int) -> (Task[Int], Task[Int]) {
    return (go worker(base), go worker(base + 2))
}

fn main() -> Int {
    var total = 0
    for __task in schedule(base: 20) { let value = __task.join();
        total = total + value
    }
    return total
}
