fn worker(value: Int) -> Int {
    return value
}

fn score(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    var index = 1
    var tasks = [go worker(3), go worker(4)]
    tasks[index] = go worker(8)

    let left = tasks[0].join()
    let right = tasks[1].join()

    return score(left, right)
}
