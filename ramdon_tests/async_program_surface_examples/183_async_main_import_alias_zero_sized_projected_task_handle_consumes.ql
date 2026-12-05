use tuple_tasks as tuples
use pair_tasks as pairs
use bundle_tasks as bundles
use make_tuple_env as tuple_env
use make_pair_env as pair_env
use make_deep_env as deep_env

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

fn tuple_tasks() -> (Task[Wrap], Task[Wrap]) {
    return (go worker(), go worker())
}

fn pair_tasks() -> Pair {
    return Pair { left: go worker(), right: go worker() }
}

fn bundle_tasks() -> Bundle {
    return Bundle { tasks: [go worker(), go worker()] }
}

fn make_tuple_env() -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (go worker(), go worker()),
        },
    }
}

fn make_pair_env() -> PairEnvelope {
    return PairEnvelope {
        payload: Pair {
            left: go worker(),
            right: go worker(),
        },
    }
}

fn make_deep_env() -> DeepEnvelope {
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
    let first = tuples()[0].join()
    let running = pairs().left
    let third = bundles().tasks[0].join()

    let fourth = (tuple_env()).payload.values[0].join()
    let awaited_running = (pair_env()).payload.left
    let sixth = (deep_env()).outer.payload.tasks[0].join()

    let second = running.join()
    let fifth = awaited_running.join()

    return score(first)
        + score(second)
        + score(third)
        + score(fourth)
        + score(fifth)
        + score(sixth)
}
