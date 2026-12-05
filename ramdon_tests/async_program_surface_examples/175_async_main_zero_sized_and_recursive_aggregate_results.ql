struct Wrap {
    values: [Int; 0],
}

struct Pair {
    left: Int,
    right: Int,
}

fn empty_values() -> [Int; 0] {
    return []
}

fn wrapped() -> Wrap {
    return Wrap { values: [] }
}

fn spawned_wrap() -> Wrap {
    return Wrap { values: [] }
}

fn recursive_worker() -> (Pair, [Int; 2]) {
    return (Pair { left: 1, right: 2 }, [3, 4])
}

fn score_zero(values: [Int; 0], value: Wrap) -> Int {
    return 1
}

fn score_recursive(result: (Pair, [Int; 2])) -> Int {
    return result[0].left + result[0].right + result[1][0] + result[1][1]
}

fn main() -> Int {
    let zero_values = empty_values()
    let zero_value = wrapped()

    let zero_task = go spawned_wrap()
    let spawned_zero_value = zero_task.join()

    let recursive_value = recursive_worker()

    let recursive_task = go recursive_worker()
    let spawned_recursive_value = recursive_task.join()

    return score_zero(zero_values, zero_value)
        + score_zero([], spawned_zero_value)
        + score_recursive(recursive_value)
        + score_recursive(spawned_recursive_value)
}
