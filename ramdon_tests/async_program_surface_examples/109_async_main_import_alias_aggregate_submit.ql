use worker as run

struct Pending {
    first: Task[Int],
    second: Task[Int],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let pending = Pending {
        first: go run(value: 20),
        second: go run(value: 22),
    }
    let first = pending.first.join()
    let running = pending.second
    let second = running.join()
    return first + second
}
