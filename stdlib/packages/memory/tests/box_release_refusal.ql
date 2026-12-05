// Layer-three regression: `box_release` releases the boxed value through the
// same ownership gate. The first release of a live box answers `0`; the second
// answers `1` and touches nothing, where before it reached `free` again and
// crashed the process (0xC0000374, STATUS_HEAP_CORRUPTION).
use std.memory.Box as Box
use std.memory.box_get as box_get
use std.memory.box_new as box_new
use std.memory.box_release as box_release

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let boxed: Box[Int] = box_new(41)
    let freed: Int = box_release(boxed)
    let twice: Int = box_release(boxed)
    return check_int(freed, 0) + check_int(twice, 1)
}
