fn worker(value: Int) -> Int {
    return value
}

fn schedule(value: Int) -> Task[Int] {
    return go worker(value)
}

fn local_return_handle(value: Int) -> Task[Int] {
    let task = go worker(value)
    return task
}

fn forward(task: Task[Int]) -> Task[Int] {
    return task
}

fn main() -> Int {
    let helper_direct = schedule(1).join()

    let helper_bound = schedule(2)
    let helper_bound_value = helper_bound.join()

    let helper_spawned = schedule(3)
    let helper_spawned_value = helper_spawned.join()

    let helper_bound_task = schedule(4)
    let helper_bound_running = helper_bound_task
    let helper_bound_spawned_value = helper_bound_running.join()

    let local_returned = local_return_handle(5)
    let local_returned_value = local_returned.join()

    let forwarded_source = go worker(6)
    let forwarded = forward(forwarded_source)
    let forwarded_value = forwarded.join()

    let spawned_source = go worker(7)
    let spawned_running = forward(spawned_source)
    let spawned_forwarded_value = spawned_running.join()

    return helper_direct
        + helper_bound_value
        + helper_spawned_value
        + helper_bound_spawned_value
        + local_returned_value
        + forwarded_value
        + spawned_forwarded_value
}
