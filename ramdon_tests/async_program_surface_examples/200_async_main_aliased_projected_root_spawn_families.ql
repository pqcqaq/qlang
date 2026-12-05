use ARITH_INDEX as ARITH_INDEX_ALIAS
use ARITH_SLOT as ARITH_SLOT_ALIAS

struct Pending {
    tasks: [Task[Int]; 2],
}

struct Slot {
    value: Int,
}

struct Bundle {
    left: Task[Int],
    right: Task[Int],
}

struct Envelope {
    bundle: Bundle,
    tail: Task[Int],
}

struct ArrayBundle {
    tasks: [Task[Int]; 2],
}

struct ArrayEnvelope {
    bundle: ArrayBundle,
    tail: Task[Int],
}

const STEP: Int = 1
const ARITH_INDEX: Int = STEP - 1
static BASE: Int = 2
static ARITH_SLOT: Slot = Slot { value: BASE - 2 }

fn worker(value: Int) -> Int {
    return value
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let slot = Slot { value: 0 }

    var nested_pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let nested_alias = nested_pending.tasks
    let nested_first = nested_alias[slot.value].join()
    nested_pending.tasks[slot.value] = go worker(nested_first + 4)
    let nested_env = Envelope {
        bundle: Bundle {
            left: nested_alias[slot.value],
            right: go worker(7),
        },
        tail: nested_pending.tasks[1],
    }
    let nested_running = nested_env.bundle.left
    let nested_second = nested_running.join()
    let nested_extra = nested_env.bundle.right.join()
    let nested_tail = nested_env.tail.join()

    var array_pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let array_alias = array_pending.tasks
    let array_first = array_alias[slot.value].join()
    array_pending.tasks[slot.value] = go worker(array_first + 4)
    let array_tasks = [array_alias[slot.value], go worker(10)]
    let array_running = array_tasks[0]
    let array_second = array_running.join()
    let array_extra = array_tasks[1].join()
    let array_tail = array_pending.tasks[1].join()

    var nested_array_pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let nested_array_alias = nested_array_pending.tasks
    let nested_array_first = nested_array_alias[slot.value].join()
    nested_array_pending.tasks[slot.value] = go worker(nested_array_first + 6)
    let nested_array_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [nested_array_alias[slot.value], go worker(12)],
        },
        tail: nested_array_pending.tasks[1],
    }
    let nested_array_running = nested_array_env.bundle.tasks[0]
    let nested_array_second = nested_array_running.join()
    let nested_array_extra = nested_array_env.bundle.tasks[1].join()
    let nested_array_tail = nested_array_env.tail.join()

    var forwarded_pending = Pending {
        tasks: [go worker(9), go worker(14)],
    }
    let forwarded_alias = forwarded_pending.tasks
    let forwarded_first = forwarded_alias[slot.value].join()
    forwarded_pending.tasks[slot.value] = go worker(forwarded_first + 8)
    let forwarded_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [forward(forwarded_alias[slot.value]), go worker(21)],
        },
        tail: forwarded_pending.tasks[1],
    }
    let forwarded_running = forwarded_env.bundle.tasks[0]
    let forwarded_second = forwarded_running.join()
    let forwarded_extra = forwarded_env.bundle.tasks[1].join()
    let forwarded_tail = forwarded_env.tail.join()

    var arithmetic_const_pending = Pending {
        tasks: [go worker(3), go worker(4)],
    }
    let arithmetic_const_alias = arithmetic_const_pending.tasks
    let arithmetic_const_first = arithmetic_const_alias[ARITH_INDEX_ALIAS].join()
    arithmetic_const_pending.tasks[0] = go worker(arithmetic_const_first + 2)
    let arithmetic_const_tasks = [arithmetic_const_alias[ARITH_INDEX_ALIAS], go worker(6)]
    let arithmetic_const_running = arithmetic_const_tasks[0]
    let arithmetic_const_second = arithmetic_const_running.join()
    let arithmetic_const_extra = arithmetic_const_tasks[1].join()
    let arithmetic_const_tail = arithmetic_const_pending.tasks[1].join()

    var arithmetic_static_pending = Pending {
        tasks: [go worker(2), go worker(5)],
    }
    let arithmetic_static_alias = arithmetic_static_pending.tasks
    let arithmetic_static_first = arithmetic_static_alias[ARITH_SLOT_ALIAS.value].join()
    arithmetic_static_pending.tasks[0] = go worker(arithmetic_static_first + 3)
    let arithmetic_static_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [forward(arithmetic_static_alias[ARITH_SLOT_ALIAS.value]), go worker(7)],
        },
        tail: arithmetic_static_pending.tasks[1],
    }
    let arithmetic_static_running = arithmetic_static_env.bundle.tasks[0]
    let arithmetic_static_second = arithmetic_static_running.join()
    let arithmetic_static_extra = arithmetic_static_env.bundle.tasks[1].join()
    let arithmetic_static_tail = arithmetic_static_env.tail.join()

    let arithmetic_const_row = ARITH_INDEX_ALIAS
    let arithmetic_const_slots = [arithmetic_const_row, arithmetic_const_row]
    let arithmetic_const_slot_alias = arithmetic_const_slots
    var arithmetic_const_composed_pending = Pending {
        tasks: [go worker(1), go worker(4)],
    }
    let arithmetic_const_composed_alias = arithmetic_const_composed_pending.tasks
    let arithmetic_const_composed_first =
        arithmetic_const_composed_alias[arithmetic_const_slot_alias[arithmetic_const_row]].join()
    arithmetic_const_composed_pending.tasks[arithmetic_const_slots[arithmetic_const_row]] =
        go worker(arithmetic_const_composed_first + 2)
    let arithmetic_const_composed_tasks = [
        arithmetic_const_composed_alias[arithmetic_const_slot_alias[arithmetic_const_row]],
        go worker(5),
    ]
    let arithmetic_const_composed_running = arithmetic_const_composed_tasks[0]
    let arithmetic_const_composed_second = arithmetic_const_composed_running.join()
    let arithmetic_const_composed_extra = arithmetic_const_composed_tasks[1].join()
    let arithmetic_const_composed_tail = arithmetic_const_composed_pending.tasks[1].join()

    let arithmetic_static_row = ARITH_SLOT_ALIAS.value
    let arithmetic_static_slots = [arithmetic_static_row, arithmetic_static_row]
    let arithmetic_static_slot_alias = arithmetic_static_slots
    var arithmetic_static_composed_pending = Pending {
        tasks: [go worker(2), go worker(6)],
    }
    let arithmetic_static_composed_alias = arithmetic_static_composed_pending.tasks
    let arithmetic_static_composed_first =
        arithmetic_static_composed_alias[arithmetic_static_slot_alias[arithmetic_static_row]].join()
    arithmetic_static_composed_pending.tasks[arithmetic_static_slots[arithmetic_static_row]] =
        go worker(arithmetic_static_composed_first + 3)
    let arithmetic_static_composed_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [
                forward(arithmetic_static_composed_alias[arithmetic_static_slot_alias[arithmetic_static_row]]),
                go worker(7),
            ],
        },
        tail: arithmetic_static_composed_pending.tasks[1],
    }
    let arithmetic_static_composed_running = arithmetic_static_composed_env.bundle.tasks[0]
    let arithmetic_static_composed_second = arithmetic_static_composed_running.join()
    let arithmetic_static_composed_extra = arithmetic_static_composed_env.bundle.tasks[1].join()
    let arithmetic_static_composed_tail = arithmetic_static_composed_env.tail.join()

    let guarded_arithmetic_const_row = ARITH_INDEX_ALIAS
    let guarded_arithmetic_const_slots = [guarded_arithmetic_const_row, guarded_arithmetic_const_row]
    let guarded_arithmetic_const_slot_alias = guarded_arithmetic_const_slots
    var guarded_arithmetic_const_pending = Pending {
        tasks: [go worker(1), go worker(3)],
    }
    let guarded_arithmetic_const_alias = guarded_arithmetic_const_pending.tasks
    if ARITH_INDEX_ALIAS == 0 {
        let guarded_arithmetic_const_first =
            guarded_arithmetic_const_alias[guarded_arithmetic_const_slot_alias[guarded_arithmetic_const_row]].join()
        guarded_arithmetic_const_pending.tasks[guarded_arithmetic_const_slots[guarded_arithmetic_const_row]] =
            go worker(guarded_arithmetic_const_first + 1)
    }
    let guarded_arithmetic_const_tasks = [
        guarded_arithmetic_const_alias[guarded_arithmetic_const_slot_alias[guarded_arithmetic_const_row]],
        go worker(4),
    ]
    let guarded_arithmetic_const_running = guarded_arithmetic_const_tasks[0]
    let guarded_arithmetic_const_second = guarded_arithmetic_const_running.join()
    let guarded_arithmetic_const_extra = guarded_arithmetic_const_tasks[1].join()
    let guarded_arithmetic_const_tail = guarded_arithmetic_const_pending.tasks[1].join()

    let guarded_arithmetic_static_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_static_slots = [guarded_arithmetic_static_row, guarded_arithmetic_static_row]
    let guarded_arithmetic_static_slot_alias = guarded_arithmetic_static_slots
    var guarded_arithmetic_static_pending = Pending {
        tasks: [go worker(2), go worker(4)],
    }
    let guarded_arithmetic_static_alias = guarded_arithmetic_static_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_static_first =
            guarded_arithmetic_static_alias[guarded_arithmetic_static_slot_alias[guarded_arithmetic_static_row]].join()
        guarded_arithmetic_static_pending.tasks[guarded_arithmetic_static_slots[guarded_arithmetic_static_row]] =
            go worker(guarded_arithmetic_static_first + 2)
    }
    let guarded_arithmetic_static_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [
                forward(guarded_arithmetic_static_alias[guarded_arithmetic_static_slot_alias[guarded_arithmetic_static_row]]),
                go worker(5),
            ],
        },
        tail: guarded_arithmetic_static_pending.tasks[1],
    }
    let guarded_arithmetic_static_running = guarded_arithmetic_static_env.bundle.tasks[0]
    let guarded_arithmetic_static_second = guarded_arithmetic_static_running.join()
    let guarded_arithmetic_static_extra = guarded_arithmetic_static_env.bundle.tasks[1].join()
    let guarded_arithmetic_static_tail = guarded_arithmetic_static_env.tail.join()

    let guarded_arithmetic_bundle_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_bundle_slots = [guarded_arithmetic_bundle_row, guarded_arithmetic_bundle_row]
    let guarded_arithmetic_bundle_slot_alias = guarded_arithmetic_bundle_slots
    var guarded_arithmetic_bundle_pending = Pending {
        tasks: [go worker(2), go worker(5)],
    }
    let guarded_arithmetic_bundle_alias = guarded_arithmetic_bundle_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_bundle_first =
            guarded_arithmetic_bundle_alias[guarded_arithmetic_bundle_slot_alias[guarded_arithmetic_bundle_row]].join()
        guarded_arithmetic_bundle_pending.tasks[guarded_arithmetic_bundle_slots[guarded_arithmetic_bundle_row]] =
            go worker(guarded_arithmetic_bundle_first + 4)
    }
    let guarded_arithmetic_bundle_tail_tasks = guarded_arithmetic_bundle_pending.tasks
    let guarded_arithmetic_bundle_forwarded =
        forward(guarded_arithmetic_bundle_alias[guarded_arithmetic_bundle_slot_alias[guarded_arithmetic_bundle_row]])
    let guarded_arithmetic_bundle_running_task = guarded_arithmetic_bundle_forwarded
    let guarded_arithmetic_bundle_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_bundle_running_task, go worker(9)],
        },
        tail: guarded_arithmetic_bundle_tail_tasks[1],
    }
    let guarded_arithmetic_bundle_root = guarded_arithmetic_bundle_env.bundle.tasks
    let guarded_arithmetic_bundle_tasks = guarded_arithmetic_bundle_root
    let guarded_arithmetic_bundle_bundled = guarded_arithmetic_bundle_tasks[0]
    let guarded_arithmetic_bundle_ready = forward(guarded_arithmetic_bundle_bundled)
    let guarded_arithmetic_bundle_running = guarded_arithmetic_bundle_ready
    let guarded_arithmetic_bundle_second = guarded_arithmetic_bundle_running.join()
    let guarded_arithmetic_bundle_extra = guarded_arithmetic_bundle_env.bundle.tasks[1].join()
    let guarded_arithmetic_bundle_tail = guarded_arithmetic_bundle_env.tail.join()

    let guarded_arithmetic_bundle_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_bundle_inline_slots = [guarded_arithmetic_bundle_inline_row, guarded_arithmetic_bundle_inline_row]
    let guarded_arithmetic_bundle_inline_slot_alias = guarded_arithmetic_bundle_inline_slots
    var guarded_arithmetic_bundle_inline_pending = Pending {
        tasks: [go worker(2), go worker(6)],
    }
    let guarded_arithmetic_bundle_inline_alias = guarded_arithmetic_bundle_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_bundle_inline_first =
            guarded_arithmetic_bundle_inline_alias[guarded_arithmetic_bundle_inline_slot_alias[guarded_arithmetic_bundle_inline_row]].join()
        guarded_arithmetic_bundle_inline_pending.tasks[guarded_arithmetic_bundle_inline_slots[guarded_arithmetic_bundle_inline_row]] =
            go worker(guarded_arithmetic_bundle_inline_first + 5)
    }
    let guarded_arithmetic_bundle_inline_tail_tasks = guarded_arithmetic_bundle_inline_pending.tasks
    let guarded_arithmetic_bundle_inline_forwarded =
        forward(guarded_arithmetic_bundle_inline_alias[guarded_arithmetic_bundle_inline_slot_alias[guarded_arithmetic_bundle_inline_row]])
    let guarded_arithmetic_bundle_inline_running_task = guarded_arithmetic_bundle_inline_forwarded
    let guarded_arithmetic_bundle_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_bundle_inline_running_task, go worker(13)],
        },
        tail: guarded_arithmetic_bundle_inline_tail_tasks[1],
    }
    let guarded_arithmetic_bundle_inline_root = guarded_arithmetic_bundle_inline_env.bundle.tasks
    let guarded_arithmetic_bundle_inline_tasks = guarded_arithmetic_bundle_inline_root
    let guarded_arithmetic_bundle_inline_running =
        forward(guarded_arithmetic_bundle_inline_tasks[0])
    let guarded_arithmetic_bundle_inline_second =
        guarded_arithmetic_bundle_inline_running.join()
    let guarded_arithmetic_bundle_inline_extra =
        guarded_arithmetic_bundle_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_bundle_inline_tail = guarded_arithmetic_bundle_inline_env.tail.join()

    let guarded_arithmetic_bundle_chain_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_bundle_chain_inline_slots = [guarded_arithmetic_bundle_chain_inline_row, guarded_arithmetic_bundle_chain_inline_row]
    let guarded_arithmetic_bundle_chain_inline_slot_alias = guarded_arithmetic_bundle_chain_inline_slots
    var guarded_arithmetic_bundle_chain_inline_pending = Pending {
        tasks: [go worker(2), go worker(7)],
    }
    let guarded_arithmetic_bundle_chain_inline_alias = guarded_arithmetic_bundle_chain_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_bundle_chain_inline_first =
            guarded_arithmetic_bundle_chain_inline_alias[guarded_arithmetic_bundle_chain_inline_slot_alias[guarded_arithmetic_bundle_chain_inline_row]].join()
        guarded_arithmetic_bundle_chain_inline_pending.tasks[guarded_arithmetic_bundle_chain_inline_slots[guarded_arithmetic_bundle_chain_inline_row]] =
            go worker(guarded_arithmetic_bundle_chain_inline_first + 6)
    }
    let guarded_arithmetic_bundle_chain_inline_tail_tasks = guarded_arithmetic_bundle_chain_inline_pending.tasks
    let guarded_arithmetic_bundle_chain_inline_forwarded =
        forward(guarded_arithmetic_bundle_chain_inline_alias[guarded_arithmetic_bundle_chain_inline_slot_alias[guarded_arithmetic_bundle_chain_inline_row]])
    let guarded_arithmetic_bundle_chain_inline_running_task = guarded_arithmetic_bundle_chain_inline_forwarded
    let guarded_arithmetic_bundle_chain_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_bundle_chain_inline_running_task, go worker(15)],
        },
        tail: guarded_arithmetic_bundle_chain_inline_tail_tasks[1],
    }
    let guarded_arithmetic_bundle_chain_inline_root =
        guarded_arithmetic_bundle_chain_inline_env.bundle.tasks
    let guarded_arithmetic_bundle_chain_inline_alias_root =
        guarded_arithmetic_bundle_chain_inline_root
    let guarded_arithmetic_bundle_chain_inline_tasks =
        guarded_arithmetic_bundle_chain_inline_alias_root
    let guarded_arithmetic_bundle_chain_inline_running =
        forward(guarded_arithmetic_bundle_chain_inline_tasks[0])
    let guarded_arithmetic_bundle_chain_inline_second =
        guarded_arithmetic_bundle_chain_inline_running.join()
    let guarded_arithmetic_bundle_chain_inline_extra =
        guarded_arithmetic_bundle_chain_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_bundle_chain_inline_tail =
        guarded_arithmetic_bundle_chain_inline_env.tail.join()

    let guarded_arithmetic_queued_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_slots = [guarded_arithmetic_queued_row, guarded_arithmetic_queued_row]
    let guarded_arithmetic_queued_slot_alias = guarded_arithmetic_queued_slots
    var guarded_arithmetic_queued_pending = Pending {
        tasks: [go worker(2), go worker(7)],
    }
    let guarded_arithmetic_queued_alias = guarded_arithmetic_queued_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_first =
            guarded_arithmetic_queued_alias[guarded_arithmetic_queued_slot_alias[guarded_arithmetic_queued_row]].join()
        guarded_arithmetic_queued_pending.tasks[guarded_arithmetic_queued_slots[guarded_arithmetic_queued_row]] =
            go worker(guarded_arithmetic_queued_first + 6)
    }
    let guarded_arithmetic_queued_tail_tasks = guarded_arithmetic_queued_pending.tasks
    let guarded_arithmetic_queued_forwarded =
        forward(guarded_arithmetic_queued_alias[guarded_arithmetic_queued_slot_alias[guarded_arithmetic_queued_row]])
    let guarded_arithmetic_queued_running_task = guarded_arithmetic_queued_forwarded
    let guarded_arithmetic_queued_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_running_task, go worker(11)],
        },
        tail: guarded_arithmetic_queued_tail_tasks[1],
    }
    let guarded_arithmetic_queued_tasks = guarded_arithmetic_queued_env.bundle.tasks
    let guarded_arithmetic_queued = guarded_arithmetic_queued_tasks[0]
    let guarded_arithmetic_queued_ready = forward(guarded_arithmetic_queued)
    let guarded_arithmetic_queued_running = guarded_arithmetic_queued_ready
    let guarded_arithmetic_queued_second = guarded_arithmetic_queued_running.join()
    let guarded_arithmetic_queued_extra = guarded_arithmetic_queued_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_tail = guarded_arithmetic_queued_env.tail.join()

    let guarded_arithmetic_queued_root_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_root_inline_slots = [guarded_arithmetic_queued_root_inline_row, guarded_arithmetic_queued_root_inline_row]
    let guarded_arithmetic_queued_root_inline_slot_alias = guarded_arithmetic_queued_root_inline_slots
    var guarded_arithmetic_queued_root_inline_pending = Pending {
        tasks: [go worker(2), go worker(11)],
    }
    let guarded_arithmetic_queued_root_inline_alias = guarded_arithmetic_queued_root_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_root_inline_first =
            guarded_arithmetic_queued_root_inline_alias[guarded_arithmetic_queued_root_inline_slot_alias[guarded_arithmetic_queued_root_inline_row]].join()
        guarded_arithmetic_queued_root_inline_pending.tasks[guarded_arithmetic_queued_root_inline_slots[guarded_arithmetic_queued_root_inline_row]] =
            go worker(guarded_arithmetic_queued_root_inline_first + 9)
    }
    let guarded_arithmetic_queued_root_inline_tail_tasks = guarded_arithmetic_queued_root_inline_pending.tasks
    let guarded_arithmetic_queued_root_inline_forwarded =
        forward(guarded_arithmetic_queued_root_inline_alias[guarded_arithmetic_queued_root_inline_slot_alias[guarded_arithmetic_queued_root_inline_row]])
    let guarded_arithmetic_queued_root_inline_running_task = guarded_arithmetic_queued_root_inline_forwarded
    let guarded_arithmetic_queued_root_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_root_inline_running_task, go worker(17)],
        },
        tail: guarded_arithmetic_queued_root_inline_tail_tasks[1],
    }
    let guarded_arithmetic_queued_root_inline_tasks = guarded_arithmetic_queued_root_inline_env.bundle.tasks
    let guarded_arithmetic_queued_root_inline_running =
        forward(guarded_arithmetic_queued_root_inline_tasks[0])
    let guarded_arithmetic_queued_root_inline_second =
        guarded_arithmetic_queued_root_inline_running.join()
    let guarded_arithmetic_queued_root_inline_extra =
        guarded_arithmetic_queued_root_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_root_inline_tail = guarded_arithmetic_queued_root_inline_env.tail.join()

    let guarded_arithmetic_queued_root_alias_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_root_alias_slots = [guarded_arithmetic_queued_root_alias_row, guarded_arithmetic_queued_root_alias_row]
    let guarded_arithmetic_queued_root_alias_slot_alias = guarded_arithmetic_queued_root_alias_slots
    var guarded_arithmetic_queued_root_alias_pending = Pending {
        tasks: [go worker(2), go worker(12)],
    }
    let guarded_arithmetic_queued_root_alias_alias = guarded_arithmetic_queued_root_alias_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_root_alias_first =
            guarded_arithmetic_queued_root_alias_alias[guarded_arithmetic_queued_root_alias_slot_alias[guarded_arithmetic_queued_root_alias_row]].join()
        guarded_arithmetic_queued_root_alias_pending.tasks[guarded_arithmetic_queued_root_alias_slots[guarded_arithmetic_queued_root_alias_row]] =
            go worker(guarded_arithmetic_queued_root_alias_first + 10)
    }
    let guarded_arithmetic_queued_root_alias_tail_tasks = guarded_arithmetic_queued_root_alias_pending.tasks
    let guarded_arithmetic_queued_root_alias_forwarded =
        forward(guarded_arithmetic_queued_root_alias_alias[guarded_arithmetic_queued_root_alias_slot_alias[guarded_arithmetic_queued_root_alias_row]])
    let guarded_arithmetic_queued_root_alias_running_task = guarded_arithmetic_queued_root_alias_forwarded
    let guarded_arithmetic_queued_root_alias_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_root_alias_running_task, go worker(19)],
        },
        tail: guarded_arithmetic_queued_root_alias_tail_tasks[1],
    }
    let guarded_arithmetic_queued_root_alias_root = guarded_arithmetic_queued_root_alias_env.bundle.tasks
    let guarded_arithmetic_queued_root_alias_tasks = guarded_arithmetic_queued_root_alias_root
    let guarded_arithmetic_queued_root_alias = guarded_arithmetic_queued_root_alias_tasks[0]
    let guarded_arithmetic_queued_root_alias_ready = forward(guarded_arithmetic_queued_root_alias)
    let guarded_arithmetic_queued_root_alias_running = guarded_arithmetic_queued_root_alias_ready
    let guarded_arithmetic_queued_root_alias_second = guarded_arithmetic_queued_root_alias_running.join()
    let guarded_arithmetic_queued_root_alias_extra =
        guarded_arithmetic_queued_root_alias_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_root_alias_tail = guarded_arithmetic_queued_root_alias_env.tail.join()

    let guarded_arithmetic_queued_root_alias_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_root_alias_inline_slots = [guarded_arithmetic_queued_root_alias_inline_row, guarded_arithmetic_queued_root_alias_inline_row]
    let guarded_arithmetic_queued_root_alias_inline_slot_alias = guarded_arithmetic_queued_root_alias_inline_slots
    var guarded_arithmetic_queued_root_alias_inline_pending = Pending {
        tasks: [go worker(2), go worker(14)],
    }
    let guarded_arithmetic_queued_root_alias_inline_alias = guarded_arithmetic_queued_root_alias_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_root_alias_inline_first =
            guarded_arithmetic_queued_root_alias_inline_alias[guarded_arithmetic_queued_root_alias_inline_slot_alias[guarded_arithmetic_queued_root_alias_inline_row]].join()
        guarded_arithmetic_queued_root_alias_inline_pending.tasks[guarded_arithmetic_queued_root_alias_inline_slots[guarded_arithmetic_queued_root_alias_inline_row]] =
            go worker(guarded_arithmetic_queued_root_alias_inline_first + 12)
    }
    let guarded_arithmetic_queued_root_alias_inline_tail_tasks =
        guarded_arithmetic_queued_root_alias_inline_pending.tasks
    let guarded_arithmetic_queued_root_alias_inline_forwarded =
        forward(guarded_arithmetic_queued_root_alias_inline_alias[guarded_arithmetic_queued_root_alias_inline_slot_alias[guarded_arithmetic_queued_root_alias_inline_row]])
    let guarded_arithmetic_queued_root_alias_inline_running_task =
        guarded_arithmetic_queued_root_alias_inline_forwarded
    let guarded_arithmetic_queued_root_alias_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_root_alias_inline_running_task, go worker(23)],
        },
        tail: guarded_arithmetic_queued_root_alias_inline_tail_tasks[1],
    }
    let guarded_arithmetic_queued_root_alias_inline_root =
        guarded_arithmetic_queued_root_alias_inline_env.bundle.tasks
    let guarded_arithmetic_queued_root_alias_inline_tasks =
        guarded_arithmetic_queued_root_alias_inline_root
    let guarded_arithmetic_queued_root_alias_inline =
        guarded_arithmetic_queued_root_alias_inline_tasks[0]
    let guarded_arithmetic_queued_root_alias_inline_running =
        forward(guarded_arithmetic_queued_root_alias_inline)
    let guarded_arithmetic_queued_root_alias_inline_second =
        guarded_arithmetic_queued_root_alias_inline_running.join()
    let guarded_arithmetic_queued_root_alias_inline_extra =
        guarded_arithmetic_queued_root_alias_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_root_alias_inline_tail =
        guarded_arithmetic_queued_root_alias_inline_env.tail.join()

    let guarded_arithmetic_queued_root_chain_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_root_chain_inline_slots = [guarded_arithmetic_queued_root_chain_inline_row, guarded_arithmetic_queued_root_chain_inline_row]
    let guarded_arithmetic_queued_root_chain_inline_slot_alias = guarded_arithmetic_queued_root_chain_inline_slots
    var guarded_arithmetic_queued_root_chain_inline_pending = Pending {
        tasks: [go worker(2), go worker(15)],
    }
    let guarded_arithmetic_queued_root_chain_inline_alias =
        guarded_arithmetic_queued_root_chain_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_root_chain_inline_first =
            guarded_arithmetic_queued_root_chain_inline_alias[guarded_arithmetic_queued_root_chain_inline_slot_alias[guarded_arithmetic_queued_root_chain_inline_row]].join()
        guarded_arithmetic_queued_root_chain_inline_pending.tasks[guarded_arithmetic_queued_root_chain_inline_slots[guarded_arithmetic_queued_root_chain_inline_row]] =
            go worker(guarded_arithmetic_queued_root_chain_inline_first + 13)
    }
    let guarded_arithmetic_queued_root_chain_inline_tail_tasks =
        guarded_arithmetic_queued_root_chain_inline_pending.tasks
    let guarded_arithmetic_queued_root_chain_inline_forwarded =
        forward(guarded_arithmetic_queued_root_chain_inline_alias[guarded_arithmetic_queued_root_chain_inline_slot_alias[guarded_arithmetic_queued_root_chain_inline_row]])
    let guarded_arithmetic_queued_root_chain_inline_running_task =
        guarded_arithmetic_queued_root_chain_inline_forwarded
    let guarded_arithmetic_queued_root_chain_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_root_chain_inline_running_task, go worker(25)],
        },
        tail: guarded_arithmetic_queued_root_chain_inline_tail_tasks[1],
    }
    let guarded_arithmetic_queued_root_chain_inline_root =
        guarded_arithmetic_queued_root_chain_inline_env.bundle.tasks
    let guarded_arithmetic_queued_root_chain_inline_alias_root =
        guarded_arithmetic_queued_root_chain_inline_root
    let guarded_arithmetic_queued_root_chain_inline_tasks =
        guarded_arithmetic_queued_root_chain_inline_alias_root
    let guarded_arithmetic_queued_root_chain_inline =
        guarded_arithmetic_queued_root_chain_inline_tasks[0]
    let guarded_arithmetic_queued_root_chain_inline_running =
        forward(guarded_arithmetic_queued_root_chain_inline)
    let guarded_arithmetic_queued_root_chain_inline_second =
        guarded_arithmetic_queued_root_chain_inline_running.join()
    let guarded_arithmetic_queued_root_chain_inline_extra =
        guarded_arithmetic_queued_root_chain_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_root_chain_inline_tail =
        guarded_arithmetic_queued_root_chain_inline_env.tail.join()

    let guarded_arithmetic_queued_root_chain_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_root_chain_slots = [guarded_arithmetic_queued_root_chain_row, guarded_arithmetic_queued_root_chain_row]
    let guarded_arithmetic_queued_root_chain_slot_alias = guarded_arithmetic_queued_root_chain_slots
    var guarded_arithmetic_queued_root_chain_pending = Pending {
        tasks: [go worker(2), go worker(13)],
    }
    let guarded_arithmetic_queued_root_chain_alias = guarded_arithmetic_queued_root_chain_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_root_chain_first =
            guarded_arithmetic_queued_root_chain_alias[guarded_arithmetic_queued_root_chain_slot_alias[guarded_arithmetic_queued_root_chain_row]].join()
        guarded_arithmetic_queued_root_chain_pending.tasks[guarded_arithmetic_queued_root_chain_slots[guarded_arithmetic_queued_root_chain_row]] =
            go worker(guarded_arithmetic_queued_root_chain_first + 11)
    }
    let guarded_arithmetic_queued_root_chain_tail_tasks = guarded_arithmetic_queued_root_chain_pending.tasks
    let guarded_arithmetic_queued_root_chain_forwarded =
        forward(guarded_arithmetic_queued_root_chain_alias[guarded_arithmetic_queued_root_chain_slot_alias[guarded_arithmetic_queued_root_chain_row]])
    let guarded_arithmetic_queued_root_chain_running_task = guarded_arithmetic_queued_root_chain_forwarded
    let guarded_arithmetic_queued_root_chain_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_root_chain_running_task, go worker(21)],
        },
        tail: guarded_arithmetic_queued_root_chain_tail_tasks[1],
    }
    let guarded_arithmetic_queued_root_chain_root = guarded_arithmetic_queued_root_chain_env.bundle.tasks
    let guarded_arithmetic_queued_root_chain_alias_root = guarded_arithmetic_queued_root_chain_root
    let guarded_arithmetic_queued_root_chain_tasks = guarded_arithmetic_queued_root_chain_alias_root
    let guarded_arithmetic_queued_root_chain = guarded_arithmetic_queued_root_chain_tasks[0]
    let guarded_arithmetic_queued_root_chain_ready = forward(guarded_arithmetic_queued_root_chain)
    let guarded_arithmetic_queued_root_chain_running = guarded_arithmetic_queued_root_chain_ready
    let guarded_arithmetic_queued_root_chain_second = guarded_arithmetic_queued_root_chain_running.join()
    let guarded_arithmetic_queued_root_chain_extra =
        guarded_arithmetic_queued_root_chain_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_root_chain_tail = guarded_arithmetic_queued_root_chain_env.tail.join()

    let guarded_arithmetic_queued_local_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_local_slots = [guarded_arithmetic_queued_local_row, guarded_arithmetic_queued_local_row]
    let guarded_arithmetic_queued_local_slot_alias = guarded_arithmetic_queued_local_slots
    var guarded_arithmetic_queued_local_pending = Pending {
        tasks: [go worker(2), go worker(8)],
    }
    let guarded_arithmetic_queued_local_alias = guarded_arithmetic_queued_local_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_local_first =
            guarded_arithmetic_queued_local_alias[guarded_arithmetic_queued_local_slot_alias[guarded_arithmetic_queued_local_row]].join()
        guarded_arithmetic_queued_local_pending.tasks[guarded_arithmetic_queued_local_slots[guarded_arithmetic_queued_local_row]] =
            go worker(guarded_arithmetic_queued_local_first + 7)
    }
    let guarded_arithmetic_queued_local_tail_tasks = guarded_arithmetic_queued_local_pending.tasks
    let guarded_arithmetic_queued_local_forwarded =
        forward(guarded_arithmetic_queued_local_alias[guarded_arithmetic_queued_local_slot_alias[guarded_arithmetic_queued_local_row]])
    let guarded_arithmetic_queued_local_running_task = guarded_arithmetic_queued_local_forwarded
    let guarded_arithmetic_queued_local_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_local_running_task, go worker(13)],
        },
        tail: guarded_arithmetic_queued_local_tail_tasks[1],
    }
    let guarded_arithmetic_queued_local_root = guarded_arithmetic_queued_local_env.bundle.tasks
    let guarded_arithmetic_queued_local_alias_root = guarded_arithmetic_queued_local_root
    let guarded_arithmetic_queued_local_tasks = guarded_arithmetic_queued_local_alias_root
    let guarded_arithmetic_queued_local = guarded_arithmetic_queued_local_tasks[0]
    let guarded_arithmetic_queued_local_alias_task = guarded_arithmetic_queued_local
    let guarded_arithmetic_queued_local_final = guarded_arithmetic_queued_local_alias_task
    let guarded_arithmetic_queued_local_ready = forward(guarded_arithmetic_queued_local_final)
    let guarded_arithmetic_queued_local_running = guarded_arithmetic_queued_local_ready
    let guarded_arithmetic_queued_local_second = guarded_arithmetic_queued_local_running.join()
    let guarded_arithmetic_queued_local_extra = guarded_arithmetic_queued_local_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_local_tail = guarded_arithmetic_queued_local_env.tail.join()

    let guarded_arithmetic_queued_local_alias_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_local_alias_slots = [guarded_arithmetic_queued_local_alias_row, guarded_arithmetic_queued_local_alias_row]
    let guarded_arithmetic_queued_local_alias_slot_alias = guarded_arithmetic_queued_local_alias_slots
    var guarded_arithmetic_queued_local_alias_pending = Pending {
        tasks: [go worker(2), go worker(10)],
    }
    let guarded_arithmetic_queued_local_alias_source = guarded_arithmetic_queued_local_alias_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_local_alias_first =
            guarded_arithmetic_queued_local_alias_source[guarded_arithmetic_queued_local_alias_slot_alias[guarded_arithmetic_queued_local_alias_row]].join()
        guarded_arithmetic_queued_local_alias_pending.tasks[guarded_arithmetic_queued_local_alias_slots[guarded_arithmetic_queued_local_alias_row]] =
            go worker(guarded_arithmetic_queued_local_alias_first + 9)
    }
    let guarded_arithmetic_queued_local_alias_tail_tasks = guarded_arithmetic_queued_local_alias_pending.tasks
    let guarded_arithmetic_queued_local_alias_forwarded =
        forward(guarded_arithmetic_queued_local_alias_source[guarded_arithmetic_queued_local_alias_slot_alias[guarded_arithmetic_queued_local_alias_row]])
    let guarded_arithmetic_queued_local_alias_running_task = guarded_arithmetic_queued_local_alias_forwarded
    let guarded_arithmetic_queued_local_alias_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_local_alias_running_task, go worker(27)],
        },
        tail: guarded_arithmetic_queued_local_alias_tail_tasks[1],
    }
    let guarded_arithmetic_queued_local_alias_root = guarded_arithmetic_queued_local_alias_env.bundle.tasks
    let guarded_arithmetic_queued_local_alias_alias_root = guarded_arithmetic_queued_local_alias_root
    let guarded_arithmetic_queued_local_alias_tasks = guarded_arithmetic_queued_local_alias_alias_root
    let guarded_arithmetic_queued_local_alias = guarded_arithmetic_queued_local_alias_tasks[0]
    let guarded_arithmetic_queued_local_alias_task = guarded_arithmetic_queued_local_alias
    let guarded_arithmetic_queued_local_alias_running = guarded_arithmetic_queued_local_alias_task
    let guarded_arithmetic_queued_local_alias_second = guarded_arithmetic_queued_local_alias_running.join()
    let guarded_arithmetic_queued_local_alias_extra =
        guarded_arithmetic_queued_local_alias_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_local_alias_tail = guarded_arithmetic_queued_local_alias_env.tail.join()

    let guarded_arithmetic_queued_local_chain_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_local_chain_slots = [guarded_arithmetic_queued_local_chain_row, guarded_arithmetic_queued_local_chain_row]
    let guarded_arithmetic_queued_local_chain_slot_alias = guarded_arithmetic_queued_local_chain_slots
    var guarded_arithmetic_queued_local_chain_pending = Pending {
        tasks: [go worker(2), go worker(11)],
    }
    let guarded_arithmetic_queued_local_chain_source = guarded_arithmetic_queued_local_chain_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_local_chain_first =
            guarded_arithmetic_queued_local_chain_source[guarded_arithmetic_queued_local_chain_slot_alias[guarded_arithmetic_queued_local_chain_row]].join()
        guarded_arithmetic_queued_local_chain_pending.tasks[guarded_arithmetic_queued_local_chain_slots[guarded_arithmetic_queued_local_chain_row]] =
            go worker(guarded_arithmetic_queued_local_chain_first + 10)
    }
    let guarded_arithmetic_queued_local_chain_tail_tasks = guarded_arithmetic_queued_local_chain_pending.tasks
    let guarded_arithmetic_queued_local_chain_forwarded =
        forward(guarded_arithmetic_queued_local_chain_source[guarded_arithmetic_queued_local_chain_slot_alias[guarded_arithmetic_queued_local_chain_row]])
    let guarded_arithmetic_queued_local_chain_running_task = guarded_arithmetic_queued_local_chain_forwarded
    let guarded_arithmetic_queued_local_chain_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_local_chain_running_task, go worker(29)],
        },
        tail: guarded_arithmetic_queued_local_chain_tail_tasks[1],
    }
    let guarded_arithmetic_queued_local_chain_root = guarded_arithmetic_queued_local_chain_env.bundle.tasks
    let guarded_arithmetic_queued_local_chain_alias_root = guarded_arithmetic_queued_local_chain_root
    let guarded_arithmetic_queued_local_chain_tasks = guarded_arithmetic_queued_local_chain_alias_root
    let guarded_arithmetic_queued_local_chain = guarded_arithmetic_queued_local_chain_tasks[0]
    let guarded_arithmetic_queued_local_chain_alias_task = guarded_arithmetic_queued_local_chain
    let guarded_arithmetic_queued_local_chain_final = guarded_arithmetic_queued_local_chain_alias_task
    let guarded_arithmetic_queued_local_chain_running = guarded_arithmetic_queued_local_chain_final
    let guarded_arithmetic_queued_local_chain_second = guarded_arithmetic_queued_local_chain_running.join()
    let guarded_arithmetic_queued_local_chain_extra =
        guarded_arithmetic_queued_local_chain_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_local_chain_tail = guarded_arithmetic_queued_local_chain_env.tail.join()

    let guarded_arithmetic_queued_local_inline_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_queued_local_inline_slots = [guarded_arithmetic_queued_local_inline_row, guarded_arithmetic_queued_local_inline_row]
    let guarded_arithmetic_queued_local_inline_slot_alias = guarded_arithmetic_queued_local_inline_slots
    var guarded_arithmetic_queued_local_inline_pending = Pending {
        tasks: [go worker(2), go worker(9)],
    }
    let guarded_arithmetic_queued_local_inline_alias = guarded_arithmetic_queued_local_inline_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_queued_local_inline_first =
            guarded_arithmetic_queued_local_inline_alias[guarded_arithmetic_queued_local_inline_slot_alias[guarded_arithmetic_queued_local_inline_row]].join()
        guarded_arithmetic_queued_local_inline_pending.tasks[guarded_arithmetic_queued_local_inline_slots[guarded_arithmetic_queued_local_inline_row]] =
            go worker(guarded_arithmetic_queued_local_inline_first + 8)
    }
    let guarded_arithmetic_queued_local_inline_tail_tasks = guarded_arithmetic_queued_local_inline_pending.tasks
    let guarded_arithmetic_queued_local_inline_forwarded =
        forward(guarded_arithmetic_queued_local_inline_alias[guarded_arithmetic_queued_local_inline_slot_alias[guarded_arithmetic_queued_local_inline_row]])
    let guarded_arithmetic_queued_local_inline_running_task = guarded_arithmetic_queued_local_inline_forwarded
    let guarded_arithmetic_queued_local_inline_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_queued_local_inline_running_task, go worker(15)],
        },
        tail: guarded_arithmetic_queued_local_inline_tail_tasks[1],
    }
    let guarded_arithmetic_queued_local_inline_root = guarded_arithmetic_queued_local_inline_env.bundle.tasks
    let guarded_arithmetic_queued_local_inline_alias_root = guarded_arithmetic_queued_local_inline_root
    let guarded_arithmetic_queued_local_inline_tasks = guarded_arithmetic_queued_local_inline_alias_root
    let guarded_arithmetic_queued_local_inline = guarded_arithmetic_queued_local_inline_tasks[0]
    let guarded_arithmetic_queued_local_inline_alias_task = guarded_arithmetic_queued_local_inline
    let guarded_arithmetic_queued_local_inline_final = guarded_arithmetic_queued_local_inline_alias_task
    let guarded_arithmetic_queued_local_inline_running = forward(guarded_arithmetic_queued_local_inline_final)
    let guarded_arithmetic_queued_local_inline_second = guarded_arithmetic_queued_local_inline_running.join()
    let guarded_arithmetic_queued_local_inline_extra = guarded_arithmetic_queued_local_inline_env.bundle.tasks[1].join()
    let guarded_arithmetic_queued_local_inline_tail = guarded_arithmetic_queued_local_inline_env.tail.join()

    let guarded_arithmetic_chain_row = ARITH_SLOT_ALIAS.value
    let guarded_arithmetic_chain_slots = [guarded_arithmetic_chain_row, guarded_arithmetic_chain_row]
    let guarded_arithmetic_chain_slot_alias = guarded_arithmetic_chain_slots
    var guarded_arithmetic_chain_pending = Pending {
        tasks: [go worker(2), go worker(6)],
    }
    let guarded_arithmetic_chain_alias = guarded_arithmetic_chain_pending.tasks
    if ARITH_SLOT_ALIAS.value == 0 {
        let guarded_arithmetic_chain_first =
            guarded_arithmetic_chain_alias[guarded_arithmetic_chain_slot_alias[guarded_arithmetic_chain_row]].join()
        guarded_arithmetic_chain_pending.tasks[guarded_arithmetic_chain_slots[guarded_arithmetic_chain_row]] =
            go worker(guarded_arithmetic_chain_first + 5)
    }
    let guarded_arithmetic_chain_tail_tasks = guarded_arithmetic_chain_pending.tasks
    let guarded_arithmetic_chain_forwarded =
        forward(guarded_arithmetic_chain_alias[guarded_arithmetic_chain_slot_alias[guarded_arithmetic_chain_row]])
    let guarded_arithmetic_chain_running_task = guarded_arithmetic_chain_forwarded
    let guarded_arithmetic_chain_env = ArrayEnvelope {
        bundle: ArrayBundle {
            tasks: [guarded_arithmetic_chain_running_task, go worker(10)],
        },
        tail: guarded_arithmetic_chain_tail_tasks[1],
    }
    let guarded_arithmetic_chain_root = guarded_arithmetic_chain_env.bundle.tasks
    let guarded_arithmetic_chain_alias_root = guarded_arithmetic_chain_root
    let guarded_arithmetic_chain_tasks = guarded_arithmetic_chain_alias_root
    let guarded_arithmetic_chain_bundled = guarded_arithmetic_chain_tasks[0]
    let guarded_arithmetic_chain_ready = forward(guarded_arithmetic_chain_bundled)
    let guarded_arithmetic_chain_running = guarded_arithmetic_chain_ready
    let guarded_arithmetic_chain_second = guarded_arithmetic_chain_running.join()
    let guarded_arithmetic_chain_extra = guarded_arithmetic_chain_env.bundle.tasks[1].join()
    let guarded_arithmetic_chain_tail = guarded_arithmetic_chain_env.tail.join()

    return nested_second
        + nested_extra
        + nested_tail
        + array_second
        + array_extra
        + array_tail
        + nested_array_second
        + nested_array_extra
        + nested_array_tail
        + forwarded_second
        + forwarded_extra
        + forwarded_tail
        + arithmetic_const_second
        + arithmetic_const_extra
        + arithmetic_const_tail
        + arithmetic_static_second
        + arithmetic_static_extra
        + arithmetic_static_tail
        + arithmetic_const_composed_second
        + arithmetic_const_composed_extra
        + arithmetic_const_composed_tail
        + arithmetic_static_composed_second
        + arithmetic_static_composed_extra
        + arithmetic_static_composed_tail
        + guarded_arithmetic_const_second
        + guarded_arithmetic_const_extra
        + guarded_arithmetic_const_tail
        + guarded_arithmetic_static_second
        + guarded_arithmetic_static_extra
        + guarded_arithmetic_static_tail
        + guarded_arithmetic_bundle_second
        + guarded_arithmetic_bundle_extra
        + guarded_arithmetic_bundle_tail
        + guarded_arithmetic_bundle_inline_second
        + guarded_arithmetic_bundle_inline_extra
        + guarded_arithmetic_bundle_inline_tail
        + guarded_arithmetic_bundle_chain_inline_second
        + guarded_arithmetic_bundle_chain_inline_extra
        + guarded_arithmetic_bundle_chain_inline_tail
        + guarded_arithmetic_queued_second
        + guarded_arithmetic_queued_extra
        + guarded_arithmetic_queued_tail
        + guarded_arithmetic_queued_root_inline_second
        + guarded_arithmetic_queued_root_inline_extra
        + guarded_arithmetic_queued_root_inline_tail
        + guarded_arithmetic_queued_root_alias_second
        + guarded_arithmetic_queued_root_alias_extra
        + guarded_arithmetic_queued_root_alias_tail
        + guarded_arithmetic_queued_root_alias_inline_second
        + guarded_arithmetic_queued_root_alias_inline_extra
        + guarded_arithmetic_queued_root_alias_inline_tail
        + guarded_arithmetic_queued_root_chain_inline_second
        + guarded_arithmetic_queued_root_chain_inline_extra
        + guarded_arithmetic_queued_root_chain_inline_tail
        + guarded_arithmetic_queued_root_chain_second
        + guarded_arithmetic_queued_root_chain_extra
        + guarded_arithmetic_queued_root_chain_tail
        + guarded_arithmetic_queued_local_second
        + guarded_arithmetic_queued_local_extra
        + guarded_arithmetic_queued_local_tail
        + guarded_arithmetic_queued_local_alias_second
        + guarded_arithmetic_queued_local_alias_extra
        + guarded_arithmetic_queued_local_alias_tail
        + guarded_arithmetic_queued_local_chain_second
        + guarded_arithmetic_queued_local_chain_extra
        + guarded_arithmetic_queued_local_chain_tail
        + guarded_arithmetic_queued_local_inline_second
        + guarded_arithmetic_queued_local_inline_extra
        + guarded_arithmetic_queued_local_inline_tail
        + guarded_arithmetic_chain_second
        + guarded_arithmetic_chain_extra
        + guarded_arithmetic_chain_tail
}
