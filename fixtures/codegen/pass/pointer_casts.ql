extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn read_word(word: *mut U8) -> Int {
    let byte: U8 = unsafe { *word }
    return byte as Int
}

fn offset_pointer(pointer: *mut U8) -> *mut U8 {
    return unsafe { pointer + 1 }
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let typed: *mut Int = block as *mut Int
    let shared: *const Int = typed as *const Int
    let address: Int = unsafe { typed as Int }
    let same: Int = unsafe { shared as Int }
    unsafe { *typed = 40 }
    let stored: Int = unsafe { *shared }
    let word: Int = read_word(block)
    let next: *mut U8 = offset_pointer(block)
    let step: Int = unsafe { next as Int } - address
    if address != same {
        return 1
    }
    if step != 1 {
        return 2
    }
    if word != 40 {
        return 3
    }
    unsafe { free(block) }
    return stored + 2
}
