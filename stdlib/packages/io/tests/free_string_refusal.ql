// Layer-three regression for the `free_string` ownership gate.
//
// `String` is a 16-byte `{ ptr, len }` value with no ownership marker. A
// literal's cell points into the module's read-only data, so before the gate
// `free_string("abc")` handed that pointer to the CRT's `free`, which trapped
// with 0xC0000374 (STATUS_HEAP_CORRUPTION) before the call could return. The
// release entry points now ask `std.memory.block_is_owned`
// (`HeapValidate(GetProcessHeap(), 0, block)`) first and answer `1` without
// touching memory when the pointer is not a live block of this process's heap.
//
// This file lives next to `smoke.ql` so a plain `ql test stdlib` runs it; the
// cases are written as small sums so the exit code names the first failure.
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.string.String.{len, byte_at}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn literal_refusal() -> Int {
    let literal: String = "abc"
    let refused: Int = free_string(literal)
    let still_there: Bool = literal.len() == 3
    let same: Int = free_string(literal)
    return check_int(refused, 1) + check_int(same, 1) + check_int(if still_there { 0 } else { 1 }, 0)
}

fn live_release_and_double_release() -> Int {
    let allocated: String = join_path("a", "b")
    let first: Int = free_string(allocated)
    let second: Int = free_string(allocated)
    return check_int(first, 0) + check_int(second, 1)
}

fn main() -> Int {
    return literal_refusal() + live_release_and_double_release()
}
