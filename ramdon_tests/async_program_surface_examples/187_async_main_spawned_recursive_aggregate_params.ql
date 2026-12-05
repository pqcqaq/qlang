struct Pair {
    left: Int,
    right: Int,
}

fn worker(pair: Pair, values: [Int; 2]) -> Int {
    return pair.right + values[1]
}

fn main() -> Int {
    let task = go worker(Pair { left: 1, right: 2 }, [3, 4])
    return task.join()
}
