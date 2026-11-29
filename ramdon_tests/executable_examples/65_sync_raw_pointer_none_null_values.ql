extern "c" {
    fn malloc(size: Int) -> *mut U8;
}

fn empty() -> *const U8 {
    return none
}

fn main() -> Int {
    let missing: *const U8 = empty()
    if missing != none {
        return 1
    }
    let block: *mut U8 = malloc(8)
    if block == none {
        return 2
    }
    let buffer: *const U8 = block
    if buffer == none {
        return 3
    }
    let null_int: *mut Int = none
    if null_int != none {
        return 4
    }
    return 41 + 1
}
