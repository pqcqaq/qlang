struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

struct Bundle {
    tasks: [Task[Int]; 2],
}

struct Envelope {
    bundle: Bundle,
    tail: Task[Int],
}

const INDEX: Int = 0

fn worker(value: Int) -> Int {
    return value
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let row_root = INDEX
    let row = row_root
    let slots = [row, row]
    let slot_root = slots
    let slot_alias_root = slot_root
    let alias_slots = slot_alias_root
    var pending = Pending {
        tasks: [go worker(8), go worker(14)],
    }
    let root = pending.tasks
    let root_alias = root
    let alias = root_alias
    let slot = Slot { value: INDEX }
    let slot_alias = slot
    if slot_alias.value == 0 {
        let first = alias[alias_slots[row]].join()
        pending.tasks[slots[row]] = go worker(first + 43)
    }
    let tail_tasks = pending.tasks
    let forwarded = forward(alias[alias_slots[row]])
    let running_task = forwarded
    let env = Envelope {
        bundle: Bundle {
            tasks: [running_task, go worker(75)],
        },
        tail: tail_tasks[1],
    }
    let bundle_root = env.bundle.tasks
    let bundle_alias_root = bundle_root
    let bundle_tasks = bundle_alias_root
    let bundled = bundle_tasks[0]
    let bundle_ready = forward(bundled)
    let running = bundle_ready
    let second = running.join()
    let extra = env.bundle.tasks[1].join()
    let tail = env.tail.join()
    return second + extra + tail
}
