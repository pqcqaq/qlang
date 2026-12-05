struct Wrap {
    values: [Int; 0],
}

struct Pair {
    left: Task[Wrap],
    right: Task[Wrap],
}

struct TuplePayload {
    values: (Task[Wrap], Task[Wrap]),
}

struct Bundle {
    tasks: [Task[Wrap]; 2],
}

struct BundleEnvelope {
    payload: Bundle,
}

struct DeepEnvelope {
    outer: BundleEnvelope,
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let first = (TuplePayload {
        values: (go worker(), go worker()),
    })
        .values[0].join()
    let running = (Pair {
        left: go worker(),
        right: go worker(),
    })
        .left
    let third = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(), go worker()],
            },
        },
    })
        .outer
        .payload
        .tasks[0].join()
    let last_running = (DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(), go worker()],
            },
        },
    })
        .outer
        .payload
        .tasks[1]
    let second = running.join()
    let last = last_running.join()
    return score(first) + score(second) + score(third) + score(last)
}
