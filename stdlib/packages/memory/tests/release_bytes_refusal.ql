// Layer-three regression: `release_bytes` refuses a pointer that is not a live
// block of this process's heap, instead of passing it to `free` (which traps
// with 0xC0000374, STATUS_HEAP_CORRUPTION). The address of a stack local is a
// readable non-heap address, so it is the cheapest "not mine" witness; the
// null fast path and the live/double-release pair pin the semantics that must
// not change.
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let local: Int = 7
    let stack: *mut U8 = unsafe { (&local) as *mut U8 }
    let refused: Int = release_bytes(stack)
    let null_block: *mut U8 = none
    let null_status: Int = release_bytes(null_block)
    let live_block: *mut U8 = alloc_bytes(8)
    let freed: Int = release_bytes(live_block)
    let twice: Int = release_bytes(live_block)
    return check_int(refused, 1) + check_int(null_status, 0) + check_int(freed, 0) + check_int(twice, 1)
}
