fn ping() -> Void {
    return
}

fn main() -> Int {
    var total = 0
    for __task in (go ping(), go ping()) { __task.join();
        total = total + 1
    }
    return total
}
