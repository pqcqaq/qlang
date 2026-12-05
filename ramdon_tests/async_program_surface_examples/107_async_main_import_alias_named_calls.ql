use worker as run
use score as total

fn worker(value: Int) -> Int {
    return value
}

fn score(left: Int, right: Int) -> Int {
    return left + right
}

fn main() -> Int {
    let task = go run(value: 20)
    let first = task.join()
    return total(right: 22, left: first)
}
