fn sum_through_pointer(count: Int) -> Int {
    var total = 0
    var index = 0
    while index < count {
        var slot: Int = index
        let pointer: *mut Int = unsafe { &slot }
        total = total + unsafe { *pointer }
        index = index + 1
    }
    return total
}

fn main() -> Int {
    var outer: Int = 3
    var round = 0
    var seen = 0
    while round < 4 {
        let shared: *const Int = unsafe { &outer }
        let mutable: *mut Int = unsafe { &outer }
        seen = seen + unsafe { *shared } + unsafe { *mutable }
        round = round + 1
    }
    if sum_through_pointer(5) != 10 {
        return 1
    }
    if seen != 24 {
        return 2
    }
    return 42
}
