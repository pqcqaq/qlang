// Regression for the ownership gate on `free_string`: releasing a `String` that
// is not a live heap block is refused (non-zero status, memory untouched)
// instead of reaching `free` and corrupting the UCRT heap.
//
// The bug this pins: a string literal lives in the module's read only data
// (`private unnamed_addr constant`), so its `{ ptr, i64 }` cell is non-null but
// is not a `malloc` block. `free` on it takes the process down with
// `0xC0000374` (STATUS_HEAP_CORRUPTION) *inside* `free`, before the callee can
// return a status. The gate asks the heap manager whether the pointer names a
// live block (`HeapValidate(GetProcessHeap(), 0, block)`), which is safe on any
// pointer, and refuses when the answer is no.
//
// A standalone `ramdon_tests` program has no package manifest, so it cannot
// `use std.io` / `use std.memory`. The gate below is the same one the standard
// library now uses (see `stdlib/packages/memory/src/lib.ql`), inlined verbatim,
// and the `String` ABI (`{ ptr, i64 }`) is read through the value's own
// address exactly as the stdlib does.
//
// Covered here:
//   1. a literal: refused with 1, stays readable, process survives;
//   2. a `malloc`-owned `String`: freed with 0 (the normal path is unchanged);
//   3. freeing the same owned `String` a second time: refused with 1.
//
// Exit codes: 42 on success, one distinct code per failed assertion.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
    fn GetProcessHeap() -> *mut U8;
    fn HeapValidate(heap: *mut U8, flags: Int, block: *const U8) -> Int;
}

/// The `{ ptr, i64 }` cell, read through the value's own address.
fn address_of(text: String) -> *mut U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let loaded: *const U8 = unsafe { *view }
    return loaded as *mut U8
}

/// The byte length, read through the value's own address.
fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

/// The shared gate: `1` only for a live block of this process's heap.
fn block_is_owned(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    let heap: *mut U8 = GetProcessHeap()
    return HeapValidate(heap, 0, block)
}

/// `0` = freed, `1` = refused and the memory was not touched. The refusal is
/// the whole point: a literal, a stack address, a pointer into the middle of a
/// block and an already released block all answer `1` here instead of trapping.
fn release_string(text: String) -> Int {
    let base: *mut U8 = address_of(text)
    let empty: *mut U8 = none
    if base == empty {
        return 0
    }
    let owned: Int = block_is_owned(base)
    if owned == 0 {
        return 1
    }
    free(base)
    return 0
}

/// A `String` whose cell is a fresh `malloc` block, built field by field.
fn build(block: *mut U8, bytes: Int) -> String {
    var out: String = "x"
    let out_slot: *mut *const U8 = unsafe { (&out) as *mut *const U8 }
    unsafe { *out_slot = block; }
    let out_len: *mut Int = unsafe { (out_slot as *mut Int) + 1 }
    unsafe { *out_len = bytes; }
    return out
}

fn main() -> Int {
    // 1. Literal: refused. The process is still here, and the literal is still
    // readable — the gate returned before touching any memory.
    let literal: String = "hello"
    let literal_status: Int = release_string(literal)
    if literal_status != 1 {
        return 1
    }
    if width_of(literal) != 5 {
        return 2
    }

    // 2. Owned: the normal path still frees.
    let block: *mut U8 = malloc(5)
    let owned: String = build(block, 5)
    let owned_status: Int = release_string(owned)
    if owned_status != 0 {
        return 3
    }

    // 3. Same owned `String` again: `String` is copyable and has no destructor,
    // so this is the double-free shape; it is refused instead of trapping.
    let twice_status: Int = release_string(owned)
    if twice_status != 1 {
        return 4
    }

    return 42
}
