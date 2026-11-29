fn store(pointer: *mut Int, value: Int) -> Int {
    unsafe {
        *pointer = value
    }
    return unsafe { *pointer }
}

fn advance(pointer: *mut Int, steps: Int) -> *mut Int {
    return unsafe { pointer + steps }
}

fn distance(first: *const Int, second: *const Int) -> Int {
    return unsafe { second - first }
}

fn before_origin(pointer: *const Int) -> Bool {
    let origin: *const Int = none
    return unsafe { pointer < origin }
}

fn main() -> Int {
    var value: Int = 39
    let pointer: *mut Int = unsafe { &value }
    let written = store(pointer, 42)
    let ahead = advance(pointer, 1)
    let behind = advance(pointer, -1)
    let apart = distance(pointer, ahead)
    let negative = unsafe { behind < pointer }
    if before_origin(pointer) {
        return 1
    }
    if written != 42 {
        return 2
    }
    if ahead == behind {
        return 3
    }
    if apart != 1 {
        return 4
    }
    if !negative {
        return 5
    }
    return value
}
