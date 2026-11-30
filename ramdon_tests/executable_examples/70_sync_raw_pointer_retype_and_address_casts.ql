extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let typed: *mut Int = block as *mut Int
    let shared: *const Int = typed as *const Int
    unsafe { *typed = 40 }
    let stored: Int = unsafe { *shared }
    let address: Int = unsafe { typed as Int }
    let same: Int = unsafe { shared as Int }
    if address != same {
        return 1
    }
    let next: *mut Int = unsafe { typed + 1 }
    let step: Int = unsafe { next as Int } - address
    if step != 8 {
        return 2
    }
    unsafe { free(block) }
    return stored + 2
}
