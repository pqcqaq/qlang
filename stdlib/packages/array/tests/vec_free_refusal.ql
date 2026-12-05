// Layer-three regression: `Vec.free` takes `move self`, so a second `free` of
// the same binding is a compile error (`local ... was used after move`) instead
// of a runtime double free. The runtime gate still matters for a Vec value that
// reaches `vec_release` without the method surface: a forged Vec over an
// already released block must be refused (memory untouched) instead of handing
// the stale pointer to `free` again.
use std.array.Vec as Vec
use std.array.vec_alloc as vec_alloc
use std.array.vec_release as vec_release

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let block: *mut U8 = vec_alloc(8)
    let raw: *mut Int = block as *mut Int
    let first: Vec[Int] = Vec { store: raw, length: 0, slots: 0 }
    first.free()
    // The block is released now. A second Vec over the same address is stale;
    // its `free()` reaches the gate inside `vec_release`, which answers non-zero
    // and leaves the memory alone, so the process stays alive.
    let second: Vec[Int] = Vec { store: raw, length: 0, slots: 0 }
    second.free()
    let refused: Int = vec_release(block)
    return check_int(refused, 1)
}
