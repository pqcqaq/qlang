use array_values as values
use tuple_values as pairs
use task_values as tasks
use make_pending as pending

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
    for value in values(8) {
        total = total + value
    }
    for value in pairs(4) {
        total = total + value
    }
    for __task in tasks(2) { let value = __task.join();
        total = total + value
    }
    for __task in pending(5).tasks { let value = __task.join();
        total = total + value
    }
    return total
}
