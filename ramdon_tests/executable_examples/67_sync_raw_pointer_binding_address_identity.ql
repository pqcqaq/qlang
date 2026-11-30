fn store(pointer: *mut Int, value: Int) -> Int {
    unsafe {
        *pointer = value;
    }
    return unsafe { *pointer }
}

fn main() -> Int {
    var value: Int = 10
    let pointer: *mut Int = unsafe { &value }
    value = 40
    let read_back = unsafe { *pointer }
    if read_back != 40 {
        return read_back
    }
    let written = store(pointer, 99)
    if written != 99 || value != 99 {
        return value
    }
    return value - 57
}
