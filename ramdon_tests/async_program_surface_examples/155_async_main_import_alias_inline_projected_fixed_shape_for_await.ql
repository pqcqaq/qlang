use scalar as make_value
use worker as run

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

fn scalar(value: Int) -> Int {
    return value
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var total = 0
    for value in (ScalarArrayPayload {
        values: [make_value(8), make_value(9)],
    })
        .values
    {
        total = total + value
    }
    for value in (ScalarTuplePayload {
        values: (make_value(4), make_value(5)),
    })
        .values
    {
        total = total + value
    }
    for __task in (TaskTuplePayload {
        values: (go run(2), go run(3)),
    })
        .values
    { let value = __task.join();
        total = total + value
    }
    for __task in (DeepPending {
        outer: PendingEnvelope {
            payload: Pending {
                tasks: [go run(5), go run(6)],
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
