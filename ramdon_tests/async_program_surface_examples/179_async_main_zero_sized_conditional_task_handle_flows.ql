struct Wrap {
    values: [Int; 0],
}

fn worker() -> Wrap {
    return Wrap { values: [] }
}

fn fresh_worker() -> Wrap {
    return Wrap { values: [] }
}

fn branch_case(flag: Bool) -> Wrap {
    if flag {
        let running = go worker()
        let first = running.join()
        return first
    }
    let fresh = go fresh_worker()
    return fresh.join()
}

fn reverse_branch_case(flag: Bool) -> Wrap {
    if flag {
        let fresh = go fresh_worker()
        return fresh.join()
    }
    let running = go worker()
    let first = running.join()
    return first
}

fn choose(flag: Bool) -> Wrap {
    if flag {
        let running = go worker()
        return running.join()
    }
    return worker()
}

fn choose_reverse(flag: Bool) -> Wrap {
    if flag {
        return worker()
    }
    let running = go worker()
    return running.join()
}

fn choose_task(flag: Bool, task: Task[Wrap]) -> Wrap {
    if flag {
        let running = task
        return running.join()
    }
    return task.join()
}

fn choose_task_reverse(flag: Bool, task: Task[Wrap]) -> Wrap {
    if flag {
        return task.join()
    }
    let running = task
    return running.join()
}

fn helper(flag: Bool) -> Wrap {
    return choose_task(flag, go worker())
}

fn helper_reverse(flag: Bool) -> Wrap {
    return choose_task_reverse(flag, go worker())
}

fn score(value: Wrap) -> Int {
    return 1
}

fn main() -> Int {
    let first = branch_case(true)
    let second = reverse_branch_case(false)
    let third = choose(true)
    let fourth = choose_reverse(false)
    let fifth = helper(true)
    let sixth = helper_reverse(false)

    return score(first)
        + score(second)
        + score(third)
        + score(fourth)
        + score(fifth)
        + score(sixth)
}
