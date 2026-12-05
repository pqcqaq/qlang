fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first_task = go worker(1)
    let second_task = go worker(2)
    let first_running = first_task
    let second_running = second_task
    let first = first_running.join()
    let second = second_running.join()
    return first + second
}
