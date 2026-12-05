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

struct TupleEnvelope {
    payload: TuplePayload,
}

struct PairEnvelope {
    payload: Pair,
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

fn tuple_env() -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (go worker(), go worker()),
        },
    }
}

fn pair_env() -> PairEnvelope {
    return PairEnvelope {
        payload: Pair {
            left: go worker(),
            right: go worker(),
        },
    }
}

fn deep_env() -> DeepEnvelope {
    return DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(), go worker()],
            },
        },
    }
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let first = tuple_env().payload.values[0].join()
    let running = pair_env().payload.left
    let third = deep_env().outer.payload.tasks[0].join()
    let last_running = deep_env().outer.payload.tasks[1]
    let second = running.join()
    let last = last_running.join()
    return score(first) + score(second) + score(third) + score(last)
}
