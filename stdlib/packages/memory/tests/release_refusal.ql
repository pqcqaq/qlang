// Layer-three regression: the typed `release[T]` goes through the same gate as
// `release_bytes`. A non-heap pointer is refused with `1` and left alone; a
// live typed allocation is released exactly once and the second release is
// refused instead of corrupting the heap.
use std.memory.alloc as alloc
use std.memory.release as release

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let cells: *mut Int = alloc(1)
    let freed: Int = release(cells)
    let twice: Int = release(cells)
    let local: Int = 3
    let stack: *mut Int = unsafe { (&local) as *mut Int }
    let refused: Int = release(stack)
    let null_cells: *mut Int = none
    let null_status: Int = release(null_cells)
    return check_int(freed, 0) + check_int(twice, 1) + check_int(refused, 1) + check_int(null_status, 0)
}
