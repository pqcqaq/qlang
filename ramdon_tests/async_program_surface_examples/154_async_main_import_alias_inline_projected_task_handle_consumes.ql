use worker as run

struct Pair {
    left: Task[Int],
    right: Task[Int],
}

struct TuplePayload {
    values: (Task[Int], Task[Int]),
}

struct Bundle {
    tasks: [Task[Int]; 2],
}

struct BundleEnvelope {
    payload: Bundle,
}

struct DeepEnvelope {
    outer: BundleEnvelope,
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first = (TuplePayload {
        values: (go run(10), go run(11)),
    })
        .values[0].join()
    let running = (Pair {
        left: go run(11),
        right: go run(12),
    })
        .left
    let third = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go run(20), go run(21)],
            },
        },
    })
        .outer
        .payload
        .tasks[0].join()
    let last_running = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go run(0), go run(1)],
            },
        },
    })
        .outer
        .payload
        .tasks[1]
    let second = running.join()
    let last = last_running.join()
    return first + second + third + last
}
