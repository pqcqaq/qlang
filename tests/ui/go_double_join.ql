fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    let first = handle.join()
    return handle.join()
}
