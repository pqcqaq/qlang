use SLOT as INDEX_ALIAS

struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

static BASE: Int = 2
static SLOT: Slot = Slot { value: BASE - 2 }

fn worker(value: Int) -> Int {
    return value
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let row = INDEX_ALIAS.value
    let slots = [row, row]
    let alias_slots = slots

    var helper_pending = Pending {
        tasks: [go worker(2), go worker(8)],
    }
    let helper_alias = helper_pending.tasks
    if INDEX_ALIAS.value == 0 {
        let helper_first = helper_alias[alias_slots[row]].join()
        helper_pending.tasks[slots[row]] = go worker(helper_first + 5)
    }
    let helper_forwarded = forward(helper_alias[alias_slots[row]])
    let helper_tail = helper_pending.tasks[1].join()
    let helper_second = helper_forwarded.join()

    var queued_pending = Pending {
        tasks: [go worker(3), go worker(11)],
    }
    let queued_alias = queued_pending.tasks
    if INDEX_ALIAS.value == 0 {
        let queued_first = queued_alias[alias_slots[row]].join()
        queued_pending.tasks[slots[row]] = go worker(queued_first + 7)
    }
    let queued_tail_tasks = queued_pending.tasks
    let queued_forwarded = forward(queued_alias[alias_slots[row]])
    let queued = queued_forwarded
    let queued_tail = queued_tail_tasks[1].join()
    let queued_running = queued
    let queued_second = queued_running.join()

    return helper_second + helper_tail + queued_second + queued_tail
}
