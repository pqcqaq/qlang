use make_handle as run

fn make_handle(value: Int) -> Task[Int] {
    return go worker(value)
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first = forward(run(value: 20)).join()
    let running = forward(run(value: 22))
    let second = running.join()
    return first + second
}
