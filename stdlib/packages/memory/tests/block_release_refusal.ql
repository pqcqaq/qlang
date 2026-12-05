// Layer-three regression: `block_release` refuses a `Block` whose address is
// not a live heap block. `block_new` accepts any address, so a block built on a
// stack local is the cheap forged-handle case; the live handle still releases
// once and the second release is refused.
use std.memory.Block as Block
use std.memory.alloc_bytes as alloc_bytes
use std.memory.block_new as block_new
use std.memory.block_release as block_release

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    let local: Int = 9
    let stack: *mut U8 = unsafe { (&local) as *mut U8 }
    let forged: Block = block_new(stack, 8)
    let refused: Int = block_release(forged)
    let live: Block = block_new(alloc_bytes(8), 8)
    let freed: Int = block_release(live)
    let twice: Int = block_release(live)
    return check_int(refused, 1) + check_int(freed, 0) + check_int(twice, 1)
}
