extern "c" {
    fn malloc(size: Int) -> *mut U8;
}

fn store(pointer: *mut Int, value: Int) -> Int {
    unsafe {
        *pointer = value;
    }
    return unsafe { *pointer }
}

fn advance(pointer: *mut Int, steps: Int) -> *mut Int {
    return unsafe { pointer + steps }
}

fn distance(first: *const Int, second: *const Int) -> Int {
    return unsafe { second - first }
}

fn main() -> Int {
    var value: Int = 7
    let pointer: *mut Int = unsafe { &value }
    let written = store(pointer, 12)
    if written != 12 {
        return 1
    }
    if value != 12 {
        return 2
    }
    let ahead = advance(pointer, 1)
    let behind = advance(pointer, -1)
    if unsafe { behind < pointer } == false {
        return 3
    }
    if unsafe { pointer > ahead } {
        return 4
    }
    if distance(pointer, ahead) != 1 {
        return 5
    }
    let block: *mut U8 = malloc(8)
    if block == none {
        return 6
    }
    let next = unsafe { block + 2 }
    if unsafe { next < block } {
        return 7
    }
    return written + distance(pointer, ahead) + 12 + 17
}
