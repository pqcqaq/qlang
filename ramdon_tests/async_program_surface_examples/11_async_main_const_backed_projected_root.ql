struct Pending {
    tasks: [Task[Int]; 2],
}

const INDEX: Int = 0

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(8), go worker(13)],
    }
    let first = pending.tasks[INDEX].join()
    pending.tasks[0] = go worker(first + 3)
    let second = pending.tasks[INDEX].join()
    let tail = pending.tasks[1].join()
    return second + tail
}
