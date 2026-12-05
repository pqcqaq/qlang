struct Pending {
    tasks: [Task[Int]; 2],
}

const INDEX: Int = 0

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(6), go worker(9)],
    }
    let alias = pending.tasks
    let first = alias[INDEX].join()
    pending.tasks[0] = go worker(first + 2)
    let second = alias[INDEX].join()
    let tail = pending.tasks[1].join()
    return second + tail
}
