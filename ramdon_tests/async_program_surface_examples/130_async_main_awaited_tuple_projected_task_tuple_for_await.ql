fn worker(value: Int) -> Int {
    return value
}

fn make_pair(base: Int) -> ((Task[Int], Task[Int]), Int) {
    return ((go worker(base), go worker(base + 2)), 0)
}

fn main() -> Int {
    let pair = make_pair(20)
    var total = 0
    for __task in pair[0] { let value = __task.join();
        total = total + value
    }
    return total
}
