use worker as run

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first = forward(go run(value: 20)).join()
    let running = forward(go run(value: 22))
    let second = running.join()
    return first + second
}
