use std.option.Option as Option

fn work() -> Int {
    return 1
}

fn main() -> Int {
    let handle = go work()
    let wrong: Int = handle.try_join()
    return wrong
}