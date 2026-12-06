fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    let first = handle.try_join()
    let second = handle.try_join()
    return 0
}