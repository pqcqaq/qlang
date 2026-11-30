fn read(pointer: *const Int) -> Int {
    return unsafe { *pointer }
}

fn empty() -> *const Int {
    return none
}

fn main() -> Int {
    var value: Int = 41
    let mutable: *mut Int = unsafe { &value }
    let shared: *const Int = mutable
    let copy = read(shared)
    let current = unsafe { *mutable }
    let missing: *const Int = empty()
    if missing != none {
        return 1
    }
    let dangling: *mut Int = none
    if dangling == none {
        return copy + current - 82
    }
    return 2
}
