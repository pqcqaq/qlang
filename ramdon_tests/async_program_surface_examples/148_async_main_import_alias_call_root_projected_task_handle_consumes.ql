use tuple_tasks as tuples
use pair_tasks as pairs
use bundle_tasks as bundles

struct Pair {
    left: Task[Int],
    right: Task[Int],
}

struct Bundle {
    tasks: [Task[Int]; 2],
}

fn worker(value: Int) -> Int {
    return value
}

fn tuple_tasks(base: Int) -> (Task[Int], Task[Int]) {
    return (go worker(base), go worker(base + 1))
}

fn pair_tasks(base: Int) -> Pair {
    return Pair { left: go worker(base), right: go worker(base + 1) }
}

fn bundle_tasks(base: Int) -> Bundle {
    return Bundle { tasks: [go worker(base), go worker(base + 1)] }
}

fn main() -> Int {
    let first = tuples(10)[0].join()
    let running = pairs(11).left
    let third = bundles(20).tasks[0].join()
    let last_running = bundles(0).tasks[1]
    let second = running.join()
    let last = last_running.join()
    return first + second + third + last
}
