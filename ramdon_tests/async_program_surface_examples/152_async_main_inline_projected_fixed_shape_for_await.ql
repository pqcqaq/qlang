struct ScalarArrayPayload {
    values: [Int; 2],
}

struct ScalarTuplePayload {
    values: (Int, Int),
}

struct TaskTuplePayload {
    values: (Task[Int], Task[Int]),
}

struct Pending {
    tasks: [Task[Int]; 2],
}

struct PendingEnvelope {
    payload: Pending,
}

struct DeepPending {
    outer: PendingEnvelope,
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var total = 0
    for value in (ScalarArrayPayload { values: [8, 9] }).values {
        total = total + value
    }
    for value in (ScalarTuplePayload { values: (4, 5) }).values {
        total = total + value
    }
    for __task in (TaskTuplePayload {
        values: (go worker(2), go worker(3)),
    })
        .values
    { let value = __task.join();
        total = total + value
    }
    for __task in (DeepPending {
        outer: PendingEnvelope {
            payload: Pending {
                tasks: [go worker(5), go worker(6)],
            },
        },
    })
        .outer
        .payload
        .tasks
    { let value = __task.join();
        total = total + value
    }
    return total
}
