fn worker() -> Int {
    return 1
}

fn fresh_worker() -> Int {
    return 2
}

fn branch_case(flag: Bool) -> Int {
    if flag {
        let running = go worker()
        let first = running.join()
        return first
    }
    let fresh = go fresh_worker()
    return fresh.join()
}

fn reverse_branch_case(flag: Bool) -> Int {
    if flag {
        let fresh = go fresh_worker()
        return fresh.join()
    }
    let running = go worker()
    let first = running.join()
    return first
}

fn choose(flag: Bool) -> Int {
    if flag {
        let running = go worker()
        return running.join()
    }
    return worker()
}

fn choose_reverse(flag: Bool) -> Int {
    if flag {
        return worker()
    }
    let running = go worker()
    return running.join()
}

fn choose_task(flag: Bool, task: Task[Int]) -> Int {
    if flag {
        let running = task
        return running.join()
    }
    return task.join()
}

fn choose_task_reverse(flag: Bool, task: Task[Int]) -> Int {
    if flag {
        return task.join()
    }
    let running = task
    return running.join()
}

fn helper(flag: Bool) -> Int {
    return choose_task(flag, go worker())
}

fn helper_reverse(flag: Bool) -> Int {
    return choose_task_reverse(flag, go worker())
}

fn score(value: Int) -> Int {
    return value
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
