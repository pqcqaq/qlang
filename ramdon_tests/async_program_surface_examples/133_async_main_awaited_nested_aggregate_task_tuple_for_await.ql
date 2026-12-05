struct Bundle {
    tasks: (Task[Int], Task[Int]),
}

struct Env {
    bundle: Bundle,
}

fn worker(value: Int) -> Int {
    return value
}

fn make_env(base: Int) -> Env {
    return Env { bundle: Bundle { tasks: (go worker(base), go worker(base + 2)) } }
}

fn main() -> Int {
    let env = make_env(20)
    var total = 0
    for __task in env.bundle.tasks { let value = __task.join();
        total = total + value
    }
    return total
}
