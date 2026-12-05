use make_tuple_env as tuples
use make_pair_env as pairs
use make_deep_env as deep

struct Pair {
    left: Task[Int],
    right: Task[Int],
}

struct TuplePayload {
    values: (Task[Int], Task[Int]),
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct PairEnvelope {
    payload: Pair,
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

fn make_tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (go worker(base), go worker(base + 1)),
        },
    }
}

fn make_pair_env(base: Int) -> PairEnvelope {
    return PairEnvelope {
        payload: Pair {
            left: go worker(base),
            right: go worker(base + 1),
        },
    }
}

fn make_deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: BundleEnvelope {
            payload: Bundle {
                tasks: [go worker(base), go worker(base + 1)],
            },
        },
    }
}

fn main() -> Int {
    let first = (tuples(10)).payload.values[0].join()
    let running = (pairs(11)).payload.left
    let third = (deep(20)).outer.payload.tasks[0].join()
    let last_running = (deep(0)).outer.payload.tasks[1]
    let second = running.join()
    let last = last_running.join()
    return first + second + third + last
}
