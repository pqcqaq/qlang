struct Slot {
    value: Int,
}

struct Pending {
    tasks: [Task[Int]; 2],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    var literal_tasks = [go worker(1), go worker(2)]
    let literal_first = literal_tasks[0].join()
    literal_tasks[0] = go worker(literal_first + 2)
    let literal_second = literal_tasks[0].join()

    let flag = true
    var conditional_literal_tasks = [go worker(3), go worker(4)]
    if flag {
        let conditional_literal_first = conditional_literal_tasks[0].join()
        conditional_literal_tasks[0] = go worker(conditional_literal_first + 2)
    }
    let conditional_literal_final = conditional_literal_tasks[0].join()

    let slot = Slot { value: 0 }

    var stable_dynamic_tasks = [go worker(5), go worker(6)]
    let stable_dynamic_first = stable_dynamic_tasks[slot.value].join()
    stable_dynamic_tasks[slot.value] = go worker(stable_dynamic_first + 2)
    let stable_dynamic_second = stable_dynamic_tasks[slot.value].join()

    var conditional_dynamic_tasks = [go worker(7), go worker(8)]
    if flag {
        let conditional_dynamic_first = conditional_dynamic_tasks[slot.value].join()
        conditional_dynamic_tasks[slot.value] = go worker(conditional_dynamic_first + 2)
    }
    let conditional_dynamic_final = conditional_dynamic_tasks[slot.value].join()

    var pending = Pending {
        tasks: [go worker(9), go worker(10)],
    }
    let projected_root_first = pending.tasks[slot.value].join()
    pending.tasks[slot.value] = go worker(projected_root_first + 2)
    let projected_root_second = pending.tasks[slot.value].join()

    return literal_first
        + literal_second
        + conditional_literal_final
        + stable_dynamic_first
        + stable_dynamic_second
        + conditional_dynamic_final
        + projected_root_first
        + projected_root_second
}
