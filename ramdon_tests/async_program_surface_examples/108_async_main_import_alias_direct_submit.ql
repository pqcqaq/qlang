use worker as run

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let direct = run(value: 20)
    let running = go run(value: 22)
    let spawned = running.join()
    return direct + spawned
}
