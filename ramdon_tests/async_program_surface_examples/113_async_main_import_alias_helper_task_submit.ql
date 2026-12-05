use make_handle as run

fn make_handle(value: Int) -> Task[Int] {
    return go worker(value)
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first = run(value: 20).join()
    let running = run(value: 22)
    let second = running.join()
    return first + second
}
