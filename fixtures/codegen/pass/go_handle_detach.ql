fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    handle.__detach()
    return 4
}