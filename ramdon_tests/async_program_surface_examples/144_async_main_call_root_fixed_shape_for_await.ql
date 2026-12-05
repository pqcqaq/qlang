struct Pending {
    tasks: [Task[Int]; 2],
}

fn worker(value: Int) -> Int {
    return value
}

fn array_values(base: Int) -> [Int; 2] {
    return [base, base + 1]
}

fn tuple_values(base: Int) -> (Int, Int) {
    return (base, base + 1)
}

fn task_values(base: Int) -> (Task[Int], Task[Int]) {
    return (go worker(base), go worker(base + 1))
}

fn make_pending(base: Int) -> Pending {
    return Pending {
        tasks: [go worker(base), go worker(base + 1)],
    }
}

fn main() -> Int {
    var total = 0
    for value in array_values(8) {
        total = total + value
    }
    for value in tuple_values(4) {
        total = total + value
    }
    for __task in task_values(2) { let value = __task.join();
        total = total + value
    }
    for __task in make_pending(5).tasks { let value = __task.join();
        total = total + value
    }
    return total
}
