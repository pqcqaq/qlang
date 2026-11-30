const SHARED: *const Int = none
const MUTABLE: *mut Int = none

fn shared() -> *const Int {
    return none
}

fn mutable() -> *mut Int {
    return none
}

fn main() -> Int {
    var count = 0
    if SHARED == MUTABLE {
        count = count + 1
    }
    if MUTABLE == SHARED {
        count = count + 1
    }
    if shared() == mutable() {
        count = count + 1
    }
    if mutable() == shared() {
        count = count + 1
    }
    if count != 4 {
        return 1
    }
    var value: Int = 41
    let pointer: *mut Int = unsafe { &value }
    let shared_pointer: *const Int = pointer
    if shared_pointer == none {
        return 2
    }
    if none == shared_pointer {
        return 3
    }
    if pointer == none {
        return 4
    }
    return 42
}
