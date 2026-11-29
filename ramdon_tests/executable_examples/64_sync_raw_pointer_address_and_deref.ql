fn read_through(pointer: *const Int) -> Int {
    return unsafe { *pointer }
}

fn main() -> Int {
    let value: Int = 36
    let pointer: *mut Int = unsafe { &value }
    let shared: *const Int = pointer
    let read_back = read_through(shared)
    let doubled = unsafe { *pointer } + read_back
    let other: Int = 6
    let distant: *mut Int = unsafe { &other }
    if pointer == distant {
        return 1
    }
    return doubled - 6
}
