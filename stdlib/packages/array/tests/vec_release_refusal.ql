// Layer-three regression: `vec_release` goes through the ownership gate. The
// pointer from `vec_alloc` is a live block: released once with `0`, and the
// second release answers `1` without touching memory (before the gate it was
// a double `free` and the process died with 0xC0000374).
use std.array.vec_alloc as vec_alloc
use std.array.vec_release as vec_release

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let block: *mut U8 = vec_alloc(16)
    let freed: Int = vec_release(block)
    let twice: Int = vec_release(block)
    return check_int(freed, 0) + check_int(twice, 1)
}
