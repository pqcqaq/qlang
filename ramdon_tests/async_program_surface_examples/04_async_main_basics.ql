fn worker(value: Int) -> Int {
    return value
}

fn make_handle(value: Int) -> Task[Int] {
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
    let direct = worker(1)

    let bound = go worker(2)
    let bound_value = bound.join()

    let running = go worker(3)
    let spawned = running.join()

    let helper = make_handle(4)
    let helper_value = helper.join()

    let local_returned = local_return_handle(5)
    let local_returned_value = local_returned.join()

    let forwarded_source = make_handle(6)
    let forwarded = forward(forwarded_source)
    let forwarded_value = forwarded.join()

    let spawned_source = make_handle(7)
    let spawned_running = forward(spawned_source)
    let spawned_forwarded_value = spawned_running.join()

    return direct
        + bound_value
        + spawned
        + helper_value
        + local_returned_value
        + forwarded_value
        + spawned_forwarded_value
}
