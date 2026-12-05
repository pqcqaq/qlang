use worker as run

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let pending = [go run(value: 20), go run(value: 22)]
    let first = pending[0].join()
    let running = pending[1]
    let second = running.join()
    return first + second
}
