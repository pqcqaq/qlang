use SELECTED_INDEX as SELECTED_INDEX_ALIAS
use SELECTED_SLOT as SELECTED_SLOT_ALIAS
use ARITH_INDEX as ARITH_INDEX_ALIAS
use ARITH_SLOT as ARITH_SLOT_ALIAS

struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

const INDEX: Int = 0
const NEXT: Int = 1
const SELECTED_INDEX: Int = if NEXT == 1 { 0 } else { 1 }
const STEP: Int = 1
const ARITH_INDEX: Int = STEP - 1

static MATCH_KEY: Int = 1
static SELECTED_SLOT: Slot = match MATCH_KEY {
    1 => Slot { value: 0 },
    _ => Slot { value: 1 },
}
static BASE: Int = 2
static ARITH_SLOT: Slot = Slot { value: BASE - 2 }

fn worker(value: Int) -> Int {
    return value
}

fn choose() -> Int {
    return 0
}

fn main() -> Int {
    var pending = Pending {
        tasks: [go worker(5), go worker(8)],
    }
    let slot = Slot { value: 0 }
    let alias = pending.tasks
    let first = alias[slot.value].join()
    pending.tasks[slot.value] = go worker(first + 4)
    let second = alias[slot.value].join()
    let tail = pending.tasks[1].join()

    var const_pending = Pending {
        tasks: [go worker(6), go worker(9)],
    }
    let const_alias = const_pending.tasks
    let const_first = const_alias[INDEX].join()
    const_pending.tasks[0] = go worker(const_first + 2)
    let const_second = const_alias[INDEX].join()
    let const_tail = const_pending.tasks[1].join()

    let row = choose()
    var composed = [go worker(1), go worker(2)]
    let slots = [row, row]
    let composed_first = composed[slots[row]].join()
    composed[slots[row]] = go worker(composed_first + 1)
    let composed_final = composed[slots[row]].join()

    var alias_sourced = [go worker(3), go worker(4)]
    let more_slots = [row, row]
    let slot_alias = more_slots
    let alias_sourced_first = alias_sourced[slot_alias[row]].join()
    alias_sourced[more_slots[row]] = go worker(alias_sourced_first + 1)
    let alias_sourced_final = alias_sourced[slot_alias[row]].join()

    var inline_if_tasks = [go worker(2), go worker(7)]
    let inline_if_first = inline_if_tasks[if true { 0 } else { 1 }].join()
    inline_if_tasks[if true { 0 } else { 1 }] = go worker(inline_if_first + 4)
    let inline_if_second = inline_if_tasks[0].join()

    var inline_match_tasks = [go worker(4), go worker(9)]
    let inline_match_first = inline_match_tasks[match 1 {
        1 => 0,
        _ => 1,
    }].join()
    inline_match_tasks[match 1 {
        1 => 0,
        _ => 1,
    }] = go worker(inline_match_first + 5)
    let inline_match_second = inline_match_tasks[0].join()

    var const_if_tasks = [go worker(6), go worker(10)]
    let const_if_first = const_if_tasks[SELECTED_INDEX].join()
    const_if_tasks[0] = go worker(const_if_first + 3)
    let const_if_second = const_if_tasks[SELECTED_INDEX].join()

    var static_match_pending = Pending {
        tasks: [go worker(3), go worker(11)],
    }
    let static_match_alias = static_match_pending.tasks
    let static_match_first = static_match_alias[SELECTED_SLOT.value].join()
    static_match_pending.tasks[0] = go worker(static_match_first + 6)
    let static_match_second = static_match_alias[SELECTED_SLOT.value].join()

    var arithmetic_const_tasks = [go worker(7), go worker(12)]
    let arithmetic_const_first = arithmetic_const_tasks[ARITH_INDEX].join()
    arithmetic_const_tasks[0] = go worker(arithmetic_const_first + 2)
    let arithmetic_const_second = arithmetic_const_tasks[ARITH_INDEX].join()

    var arithmetic_projected_tasks = [go worker(8), go worker(13)]
    let arithmetic_slot = Slot { value: 3 - 3 }
    let arithmetic_projected_first = arithmetic_projected_tasks[arithmetic_slot.value].join()
    arithmetic_projected_tasks[0] = go worker(arithmetic_projected_first + 4)
    let arithmetic_projected_second = arithmetic_projected_tasks[1 - 1].join()

    var aliased_branch_const_tasks = [go worker(9), go worker(14)]
    let aliased_branch_const_first = aliased_branch_const_tasks[SELECTED_INDEX_ALIAS].join()
    aliased_branch_const_tasks[0] = go worker(aliased_branch_const_first + 1)
    let aliased_branch_const_second = aliased_branch_const_tasks[SELECTED_INDEX_ALIAS].join()

    var aliased_branch_static_pending = Pending {
        tasks: [go worker(4), go worker(15)],
    }
    let aliased_branch_static_alias = aliased_branch_static_pending.tasks
    let aliased_branch_static_first = aliased_branch_static_alias[SELECTED_SLOT_ALIAS.value].join()
    aliased_branch_static_pending.tasks[0] = go worker(aliased_branch_static_first + 5)
    let aliased_branch_static_second = aliased_branch_static_alias[SELECTED_SLOT_ALIAS.value].join()

    var aliased_arithmetic_const_tasks = [go worker(10), go worker(16)]
    let aliased_arithmetic_const_first = aliased_arithmetic_const_tasks[ARITH_INDEX_ALIAS].join()
    aliased_arithmetic_const_tasks[0] = go worker(aliased_arithmetic_const_first + 2)
    let aliased_arithmetic_const_second = aliased_arithmetic_const_tasks[ARITH_INDEX_ALIAS].join()

    var aliased_arithmetic_static_pending = Pending {
        tasks: [go worker(5), go worker(17)],
    }
    let aliased_arithmetic_static_alias = aliased_arithmetic_static_pending.tasks
    let aliased_arithmetic_static_first =
        aliased_arithmetic_static_alias[ARITH_SLOT_ALIAS.value].join()
    aliased_arithmetic_static_pending.tasks[0] = go worker(aliased_arithmetic_static_first + 4)
    let aliased_arithmetic_static_second =
        aliased_arithmetic_static_alias[ARITH_SLOT_ALIAS.value].join()

    return first
        + second
        + tail
        + const_first
        + const_second
        + const_tail
        + composed_first
        + composed_final
        + alias_sourced_first
        + alias_sourced_final
        + inline_if_first
        + inline_if_second
        + inline_match_first
        + inline_match_second
        + const_if_first
        + const_if_second
        + static_match_first
        + static_match_second
        + arithmetic_const_first
        + arithmetic_const_second
        + arithmetic_projected_first
        + arithmetic_projected_second
        + aliased_branch_const_first
        + aliased_branch_const_second
        + aliased_branch_static_first
        + aliased_branch_static_second
        + aliased_arithmetic_const_first
        + aliased_arithmetic_const_second
        + aliased_arithmetic_static_first
        + aliased_arithmetic_static_second
}
