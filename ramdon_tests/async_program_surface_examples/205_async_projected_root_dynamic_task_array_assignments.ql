struct Pending {
    tasks: [Task[Int]; 2],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var index = 1
    var pending = Pending { tasks: [go worker(3), go worker(4)] }
    pending.tasks[index] = go worker(9)
    let left = pending.tasks[0].join()
    let right = pending.tasks[1].join()
    return left + right
}
