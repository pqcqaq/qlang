use ARITH_INDEX as ARITH_INDEX_ALIAS
use ARITH_SLOT as ARITH_SLOT_ALIAS

struct Slot {
    value: Int,
}

struct Pending {
    tasks: [Task[Int]; 2],
}

const INDEX: Int = 0
const STEP: Int = 1
const ARITH_INDEX: Int = STEP - 1
static BASE: Int = 2
static ARITH_SLOT: Slot = Slot { value: BASE - 2 }

fn worker(value: Int) -> Int {
    return value
}

fn direct_guard_refine(index: Int) -> Int {
    var tasks = [go worker(1), go worker(2)]
    if index == 0 {
        let first = tasks[index].join()
        tasks[0] = go worker(first + 1)
    }
    let final_value = tasks[0].join()
    let tail = tasks[1].join()
    return final_value + tail
}

fn projected_guard_refine() -> Int {
    var tasks = [go worker(3), go worker(4)]
    let slot = Slot { value: 0 }
    if slot.value == 0 {
        let first = tasks[slot.value].join()
        tasks[0] = go worker(first + 1)
    }
    let final_value = tasks[0].join()
    let tail = tasks[1].join()
    return final_value + tail
}

fn aliased_projected_root_guard_refine() -> Int {
    var pending = Pending {
        tasks: [go worker(5), go worker(6)],
    }
    let slot = Slot { value: 0 }
    let alias = pending.tasks
    if slot.value == 0 {
        let first = alias[slot.value].join()
        pending.tasks[0] = go worker(first + 1)
    }
    let final_value = alias[0].join()
    let tail = pending.tasks[1].join()
    return final_value + tail
}

fn const_backed_alias_root_guard_refine() -> Int {
    var pending = Pending {
        tasks: [go worker(7), go worker(8)],
    }
    let alias = pending.tasks
    let slot = Slot { value: INDEX }
    if slot.value == 0 {
        let first = alias[slot.value].join()
        pending.tasks[0] = go worker(first + 1)
    }
    let final_value = alias[0].join()
    let tail = pending.tasks[1].join()
    return final_value + tail
}

fn arithmetic_const_guard_refine() -> Int {
    var tasks = [go worker(9), go worker(10)]
    if ARITH_INDEX == 0 {
        let first = tasks[ARITH_INDEX].join()
        tasks[0] = go worker(first + 1)
    }
    let final_value = tasks[0].join()
    let tail = tasks[1].join()
    return final_value + tail
}

fn arithmetic_projected_guard_refine() -> Int {
    var tasks = [go worker(11), go worker(12)]
    let slot = Slot { value: 2 - 2 }
    if slot.value == 0 {
        let first = tasks[slot.value].join()
        tasks[0] = go worker(first + 1)
    }
    let final_value = tasks[0].join()
    let tail = tasks[1].join()
    return final_value + tail
}

fn arithmetic_const_alias_guard_refine() -> Int {
    var tasks = [go worker(13), go worker(14)]
    if ARITH_INDEX_ALIAS == 0 {
        let first = tasks[ARITH_INDEX_ALIAS].join()
        tasks[0] = go worker(first + 1)
    }
    let final_value = tasks[0].join()
    let tail = tasks[1].join()
    return final_value + tail
}

fn arithmetic_static_alias_projected_root_guard_refine() -> Int {
    var pending = Pending {
        tasks: [go worker(15), go worker(16)],
    }
    let alias = pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let first = alias[ARITH_SLOT_ALIAS.value].join()
        pending.tasks[0] = go worker(first + 1)
    }
    let final_value = alias[0].join()
    let tail = pending.tasks[1].join()
    return final_value + tail
}

fn main() -> Int {
    let first = direct_guard_refine(0)
    let second = projected_guard_refine()
    let third = aliased_projected_root_guard_refine()
    let fourth = const_backed_alias_root_guard_refine()
    let fifth = arithmetic_const_guard_refine()
    let sixth = arithmetic_projected_guard_refine()
    let seventh = arithmetic_const_alias_guard_refine()
    let eighth = arithmetic_static_alias_projected_root_guard_refine()
    return first + second + third + fourth + fifth + sixth + seventh + eighth
}
