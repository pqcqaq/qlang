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
        values: (go worker(10), go worker(11)),
    })
        .values[0].join()
    let running = (Pair {
        left: go worker(11),
        right: go worker(12),
    })
        .left
    let third = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(20), go worker(21)],
            },
        },
    })
        .outer
        .payload
        .tasks[0].join()
    let last_running = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(0), go worker(1)],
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
