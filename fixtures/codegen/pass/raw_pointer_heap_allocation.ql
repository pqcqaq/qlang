extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn allocate(value: Int) -> *mut Int {
    let bytes: Int = 8
    let block: *mut U8 = unsafe { malloc(bytes) }
    let slot: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *slot = value;
    }
    return slot
}

fn release(pointer: *mut Int) -> Int {
    let raw: *mut U8 = unsafe { pointer as *mut U8 }
    unsafe {
        free(raw);
    }
    return 0
}

fn main() -> Int {
    let slot: *mut Int = allocate(41)
    let read_back: Int = unsafe { *slot }
    let released: Int = release(slot)
    if slot == none {
        return 1
    }
    return read_back + released + 1
}
