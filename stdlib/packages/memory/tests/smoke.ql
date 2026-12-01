use std.memory.Block as Block
use std.memory.Box as Box
use std.memory.alloc as alloc
use std.memory.alloc_bytes as alloc_bytes
use std.memory.alloc_zeroed as alloc_zeroed
use std.memory.alloc_zeroed_bytes as alloc_zeroed_bytes
use std.memory.block_address as block_address
use std.memory.block_is_empty as block_is_empty
use std.memory.block_new as block_new
use std.memory.block_release as block_release
use std.memory.block_size as block_size
use std.memory.box_get as box_get
use std.memory.box_new as box_new
use std.memory.box_pointer as box_pointer
use std.memory.box_release as box_release
use std.memory.box_set as box_set
use std.memory.read as read
use std.memory.realloc_bytes as realloc_bytes
use std.memory.release as release
use std.memory.release_bytes as release_bytes
use std.memory.type_size as type_size
use std.memory.write as write

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

// --- raw bytes ------------------------------------------------------------

// The raw-pointer surface (`at`/`get`/`set`/`fill`/`swap`/`zero_bytes`/
// `copy_bytes`/`move_bytes`/`realloc_typed`) is not part of `std.memory` any
// more, so the test spells the same operations inline. They stay local helpers
// here: writing them out at every call site would bury what is being tested.

fn slot[T](pointer: *mut T, index: Int) -> *mut T {
    return unsafe { pointer + index }
}

fn load[T](pointer: *mut T, index: Int) -> T {
    let place: *mut T = unsafe { pointer + index }
    return unsafe { *place }
}

fn store[T](pointer: *mut T, index: Int, value: T) -> Int {
    let place: *mut T = unsafe { pointer + index }
    unsafe {
        *place = value;
    }
    return 0
}

fn fill_slots[T](pointer: *mut T, count: Int, value: T) -> Int {
    var index: Int = 0
    while index < count {
        let written: Int = store(pointer, index, value)
        index = index + 1
    }
    return 0
}

fn swap_slots[T](left: *mut T, right: *mut T) -> Int {
    let first: T = unsafe { *left }
    let second: T = unsafe { *right }
    unsafe {
        *left = second;
        *right = first;
    }
    return 0
}

fn clear_bytes(pointer: *mut U8, bytes: Int) -> Int {
    var index: Int = 0
    while index < bytes {
        let place: *mut U8 = unsafe { pointer + index }
        unsafe {
            *place = 0 as U8;
        }
        index = index + 1
    }
    return 0
}

fn copy_bytes_local(target: *mut U8, source: *const U8, bytes: Int) -> Int {
    var index: Int = 0
    while index < bytes {
        let from: *const U8 = unsafe { source + index }
        let to: *mut U8 = unsafe { target + index }
        let byte: U8 = unsafe { *from }
        unsafe {
            *to = byte;
        }
        index = index + 1
    }
    return 0
}

fn bytes_level() -> Int {
    let block: *mut U8 = alloc_bytes(32)
    let handle: Block = block_new(block, 32)
    let address: *mut U8 = block_address(handle)
    let cells: *mut Int = unsafe { address as *mut Int }
    let planted_first: Int = store(cells, 0, 11)
    let planted_second: Int = store(cells, 1, 22)
    let first: Int = load(cells, 0)
    let second: Int = load(cells, 1)
    let cleared: Int = clear_bytes(address, 32)
    let after_clear: Int = load(cells, 0)
    let freed: Int = block_release(handle)
    return check_bool(block_is_empty(handle), false) + check_int(block_size(handle), 32) + check_int(first, 11) + check_int(second, 22) + check_int(cleared, 0) + check_int(after_clear, 0) + check_int(freed, 0)
}

fn byte_copy_level() -> Int {
    let source: *mut U8 = alloc_bytes(24)
    let target: *mut U8 = alloc_bytes(24)
    let cells: *mut Int = unsafe { source as *mut Int }
    let planted: Int = store(cells, 0, 41)
    let source_view: *const U8 = unsafe { source as *const U8 }
    let copied: Int = copy_bytes_local(target, source_view, 24)
    let target_cells: *mut Int = unsafe { target as *mut Int }
    let value: Int = load(target_cells, 0)
    let status: Int = check_int(copied, 0) + check_int(value, 41)
    let freed_source: Int = release_bytes(source)
    let freed_target: Int = release_bytes(target)
    return status + check_int(freed_source, 0) + check_int(freed_target, 0)
}

fn realloc_level() -> Int {
    let block: *mut U8 = alloc_bytes(8)
    let cells: *mut Int = unsafe { block as *mut Int }
    let planted: Int = store(cells, 0, 5)
    let grown: *mut U8 = realloc_bytes(block, 64)
    let grown_cells: *mut Int = unsafe { grown as *mut Int }
    let kept: Int = load(grown_cells, 0)
    let placed: Int = store(grown_cells, 7, 9)
    let written: Int = load(grown_cells, 7)
    let freed: Int = release_bytes(grown)
    return check_int(kept, 5) + check_int(written, 9) + check_int(freed, 0)
}

// --- typed elements -------------------------------------------------------

fn element_size_level() -> Int {
    let int_witness: *mut Int = none
    let byte_witness: *mut U8 = none
    return check_int(type_size(int_witness), 8) + check_int(type_size(byte_witness), 1)
}

fn typed_level() -> Int {
    let witness: *mut Int = none
    let cells: *mut Int = alloc(witness, 4)
    let allocated: Int = check_bool(cells == none, false)
    let slot_zero: *mut Int = slot(cells, 0)
    let slot_one: *mut Int = slot(cells, 1)
    let slot_two: *mut Int = slot(cells, 2)
    write(slot_zero, 11);
    let planted_second: Int = store(cells, 1, 22)
    let planted_third: Int = store(cells, 2, 33)
    let first: Int = read(slot_zero)
    let second: Int = load(cells, 1)
    let third: Int = load(cells, 2)
    let swapped: Int = swap_slots(slot_zero, slot_two)
    let swapped_first: Int = load(cells, 0)
    let swapped_third: Int = load(cells, 2)
    let filled: Int = fill_slots(cells, 4, 7)
    let filled_last: Int = load(cells, 3)
    let status: Int = allocated + check_int(first, 11) + check_int(second, 22) + check_int(third, 33) + check_int(swapped_first, 33) + check_int(swapped_third, 11) + check_int(filled_last, 7)
    let widened: *mut U8 = unsafe { cells as *mut U8 }
    let grown: *mut Int = unsafe { realloc_bytes(widened, 8 * type_size(witness)) as *mut Int }
    let grown_placed: Int = store(grown, 7, 99)
    let grow_status: Int = check_bool(grown == none, false) + check_int(load(grown, 7), 99) + check_int(load(grown, 0), 7)
    let freed: Int = release(grown)
    return status + grow_status + check_int(freed, 0)
}

fn zeroed_level() -> Int {
    let witness: *mut Int = none
    let cells: *mut Int = alloc_zeroed(witness, 3)
    let status: Int = check_int(load(cells, 0), 0) + check_int(load(cells, 2), 0)
    let freed: Int = release(cells)
    return status + check_int(freed, 0)
}

// --- Box[T] ---------------------------------------------------------------

fn box_level() -> Int {
    let boxed: Box[Int] = box_new(41)
    let initial: Int = box_get(boxed)
    let raw: *mut Int = box_pointer(boxed)
    let updated: Int = box_set(boxed, 42)
    let after: Int = box_get(boxed)
    let freed: Int = box_release(boxed)
    return check_int(initial, 41) + check_bool(raw == none, false) + check_int(updated, 0) + check_int(after, 42) + check_int(freed, 0)
}

// --- linked structure -----------------------------------------------------
//
// `struct Node` holds `*mut Node`. The LLVM backend cannot report the layout of
// that type (`ql run`/`ql build` overflow the Rust stack while lowering it), so
// the node is NOT allocated through the generic `alloc[T]`; the buffer comes
// from `alloc_bytes` and the pointer is bound with `var`, then cast. Reads and
// writes go through `unsafe` field access, which lowers fine.

struct Node {
    value: Int,
    next: *mut Node,
}

fn word_bytes() -> Int {
    let probe: *mut Int = none
    return type_size(probe)
}

fn node_bytes() -> Int {
    return word_bytes() + word_bytes()
}

fn node_new(value: Int, next: *mut Node) -> *mut Node {
    let raw: *mut U8 = alloc_bytes(node_bytes())
    var node: *mut Node = unsafe { raw as *mut Node }
    unsafe {
        (*node).value = value;
    }
    unsafe {
        (*node).next = next;
    }
    return node
}

fn node_value(node: *mut Node) -> Int {
    return unsafe { (*node).value }
}

fn node_next(node: *mut Node) -> *mut Node {
    var following: *mut Node = unsafe { (*node).next }
    return following
}

fn free_node(node: *mut Node) -> Int {
    let raw: *mut U8 = unsafe { node as *mut U8 }
    return release_bytes(raw)
}

fn list_len(head: *mut Node) -> Int {
    var walk: *mut Node = head
    var count: Int = 0
    while walk != none {
        count = count + 1
        walk = node_next(walk)
    }
    return count
}

fn list_sum(head: *mut Node) -> Int {
    var walk: *mut Node = head
    var total: Int = 0
    while walk != none {
        total = total + node_value(walk)
        walk = node_next(walk)
    }
    return total
}

fn list_last(head: *mut Node) -> Int {
    var walk: *mut Node = head
    var last: Int = 0
    while walk != none {
        last = node_value(walk)
        walk = node_next(walk)
    }
    return last
}

fn list_release(head: *mut Node) -> Int {
    var walk: *mut Node = head
    while walk != none {
        var following: *mut Node = node_next(walk)
        let freed: Int = free_node(walk)
        walk = following
    }
    return 0
}

fn linked_level() -> Int {
    let empty: *mut Node = none
    var head: *mut Node = node_new(1, empty)
    head = node_new(2, head)
    head = node_new(3, head)
    head = node_new(4, head)
    let length: Int = list_len(head)
    let total: Int = list_sum(head)
    let last: Int = list_last(head)
    let status: Int = check_int(length, 4) + check_int(total, 10) + check_int(last, 1)
    let freed: Int = list_release(head)
    return status + check_int(freed, 0)
}

// The two zero-size answers are C's and they are not symmetric, so both are
// pinned here: `alloc_bytes(0)` is an ordinary non-null block that must be
// released, while `realloc_bytes(p, 0)` IS the release — it frees `p` and
// answers null. A caller that read that null as a failure would leak, and one
// that freed `p` afterwards would double free.
fn zero_size_level() -> Int {
    let empty_block: *mut U8 = alloc_bytes(0)
    let empty_is_null: Bool = empty_block == none
    let released_empty: Int = release_bytes(empty_block)
    let live_block: *mut U8 = alloc_bytes(16)
    let shrunk: *mut U8 = realloc_bytes(live_block, 0)
    let shrunk_is_null: Bool = shrunk == none
    return check_bool(empty_is_null, false) + check_int(released_empty, 0) + check_bool(shrunk_is_null, true)
}

fn main() -> Int {
    return bytes_level() + byte_copy_level() + realloc_level() + element_size_level() + typed_level() + zeroed_level() + box_level() + linked_level() + zero_size_level()
}
