package std.memory

// Heap allocation primitives.
//
// Two rules shape this file, both forced by how `ql` bridges packages:
//
// 1. A generic function body is copied into the consuming package, and the copy
//    does not carry this package's `extern "c"` block. A generic body that
//    names `malloc` therefore fails in the consumer with
//    `unresolved value 'malloc'`.
// 2. The same copy cannot call another generic function of this package, so a
//    generic entry point may only call NON-generic functions.
//
// Consequently the externs live behind non-generic `*_bytes` functions, and the
// generic functions do their pointer arithmetic inline instead of delegating.
//
// IMPORT REQUIREMENT — read this before using a generic form.
//
// A consumer that imports a generic entry point imports a copy of its body, and
// that body calls the concrete helpers by name. The helpers therefore have to be
// in scope at the call site too, or the consumer fails to build with
//
//     error: src/main.ql:14:24: unresolved value `alloc_bytes`
//           let raw: *mut U8 = alloc_bytes(bytes)
//                               ^^^^^^^^^^ could not resolve this value
//
// — a name the consumer never wrote. The requirement is a property of the
// bridge, not a bug in the call, and there are two ways to satisfy it:
//
// 1. Whole package import, which brings every public value in, helpers
//    included. This is the recommended form and the one to reach for first:
//
//        use std.memory
//        let buffer: *mut Int = alloc(witness, 4)
//
// 2. Import the generic entry points and the helpers their bodies reference:
//
//        use std.memory.alloc as galloc
//        use std.memory.release as grelease
//        use std.memory.alloc_bytes as alloc_bytes
//        use std.memory.release_bytes as release_bytes
//
// Which helpers each generic form needs: `alloc` / `alloc_zeroed` /
// `realloc_typed` / `release` / `type_size` pull in `alloc_bytes`,
// `alloc_zeroed_bytes`, `realloc_bytes` and `release_bytes` (the pointer
// arithmetic is inline, so `at` / `read` / `write` / `get` / `set` pull in
// nothing). `Box[T]`'s methods are generic too and need the same four.
//
// The helpers are `pub` for exactly this reason. They are also usable on their
// own as an untyped layer — the bytes API — which is the other half of this
// package.
extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn calloc(count: Int, bytes: Int) -> *mut U8;
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
    fn memset(target: *mut U8, value: Int, bytes: Int) -> *mut U8;
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8;
    fn memmove(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8;
}

/// A raw heap buffer that remembers how many bytes it owns.
pub struct Block {
    address: *mut U8,
    size: Int,
}

/// One owned heap value. There is no language-level `Box`, so this is a
/// one-field struct whose payload pointer is the whole value.
pub struct Box[T] {
    pointer: *mut T,
}

// --- bytes ----------------------------------------------------------------

/// A `malloc` of `bytes`, `null` on failure.
///
/// `alloc_bytes(0)` is NOT null: C guarantees a unique pointer that may be
/// freed, because `malloc(0)` is required to return either null or a pointer
/// that `free` accepts, and this libc returns the latter. So `0` in does not
/// mean "no block", and the result must still be released.
pub fn alloc_bytes(bytes: Int) -> *mut U8 {
    return unsafe { malloc(bytes) }
}

pub fn alloc_zeroed_bytes(count: Int, bytes: Int) -> *mut U8 {
    return unsafe { calloc(count, bytes) }
}

/// A `realloc` of `block` to `bytes`, `null` on failure.
///
/// Two answers here differ from `alloc_bytes` and from each other:
///
/// - `realloc_bytes(block, 0)` FREES `block` and returns null — it is the
///   release, not a zero-length block, and the caller must not touch `block`
///   afterwards. Use it as `pointer = realloc_bytes(pointer, 0)` or call
///   `release_bytes` instead; do not treat the null as a failure to handle.
/// - A failure returns null and leaves `block` allocated and valid, so a null
///   result is ambiguous in general. Assign through one pointer so the null tells
///   you which case you got: `pointer = realloc_bytes(pointer, bytes)`, and
///   treat a null `pointer` after a non-zero `bytes` as failure (the old block
///   leaked, which is the lesser of the two problems).
pub fn realloc_bytes(block: *mut U8, bytes: Int) -> *mut U8 {
    return unsafe { realloc(block, bytes) }
}

pub fn release_bytes(block: *mut U8) -> Int {
    unsafe {
        free(block);
    }
    return 0
}

pub fn zero_bytes(block: *mut U8, bytes: Int) -> Int {
    unsafe {
        memset(block, 0, bytes);
    }
    return 0
}

pub fn copy_bytes(target: *mut U8, source: *const U8, bytes: Int) -> Int {
    unsafe {
        memcpy(target, source, bytes);
    }
    return 0
}

pub fn move_bytes(target: *mut U8, source: *const U8, bytes: Int) -> Int {
    unsafe {
        memmove(target, source, bytes);
    }
    return 0
}

// --- typed elements -------------------------------------------------------
//
// `sizeof` does not exist, so the size of `T` is read off pointer
// arithmetic on a witness pointer of that type:
// `(witness + 1) as Int - witness as Int`.

pub fn type_size[T](witness: *mut T) -> Int {
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    return next_bytes - base_bytes
}

pub fn alloc[T](witness: *mut T, count: Int) -> *mut T {
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    let bytes: Int = (next_bytes - base_bytes) * count
    let raw: *mut U8 = alloc_bytes(bytes)
    return unsafe { raw as *mut T }
}

pub fn alloc_zeroed[T](witness: *mut T, count: Int) -> *mut T {
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    let raw: *mut U8 = alloc_zeroed_bytes(count, next_bytes - base_bytes)
    return unsafe { raw as *mut T }
}

pub fn realloc_typed[T](witness: *mut T, pointer: *mut T, count: Int) -> *mut T {
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    let bytes: Int = (next_bytes - base_bytes) * count
    let raw: *mut U8 = unsafe { pointer as *mut U8 }
    return unsafe { realloc_bytes(raw, bytes) as *mut T }
}

pub fn release[T](pointer: *mut T) -> Int {
    let raw: *mut U8 = unsafe { pointer as *mut U8 }
    return release_bytes(raw)
}

pub fn at[T](pointer: *mut T, index: Int) -> *mut T {
    return unsafe { pointer + index }
}

pub fn read[T](pointer: *mut T) -> T {
    return unsafe { *pointer }
}

pub fn write[T](pointer: *mut T, value: T) -> Int {
    unsafe {
        *pointer = value;
    }
    return 0
}

pub fn get[T](pointer: *mut T, index: Int) -> T {
    let slot: *mut T = unsafe { pointer + index }
    return unsafe { *slot }
}

pub fn set[T](pointer: *mut T, index: Int, value: T) -> Int {
    let slot: *mut T = unsafe { pointer + index }
    unsafe {
        *slot = value;
    }
    return 0
}

pub fn fill[T](pointer: *mut T, count: Int, value: T) -> Int {
    var index: Int = 0
    while index < count {
        let slot: *mut T = unsafe { pointer + index }
        unsafe {
            *slot = value;
        }
        index = index + 1
    }
    return 0
}

pub fn swap[T](left: *mut T, right: *mut T) -> Int {
    let first: T = unsafe { *left }
    let second: T = unsafe { *right }
    unsafe {
        *left = second;
        *right = first;
    }
    return 0
}

// --- Box[T] ---------------------------------------------------------------

pub fn box_new[T](value: T) -> Box[T] {
    let witness: *mut T = none
    let next: *mut T = unsafe { witness + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { witness as Int }
    let raw: *mut U8 = alloc_bytes(next_bytes - base_bytes)
    let pointer: *mut T = unsafe { raw as *mut T }
    unsafe {
        *pointer = value;
    }
    return Box { pointer: pointer }
}

pub fn box_get[T](boxed: Box[T]) -> T {
    let pointer: *mut T = boxed.pointer
    return unsafe { *pointer }
}

pub fn box_set[T](boxed: Box[T], value: T) -> Int {
    let pointer: *mut T = boxed.pointer
    unsafe {
        *pointer = value;
    }
    return 0
}

pub fn box_pointer[T](boxed: Box[T]) -> *mut T {
    return boxed.pointer
}

pub fn box_release[T](boxed: Box[T]) -> Int {
    let pointer: *mut T = boxed.pointer
    let raw: *mut U8 = unsafe { pointer as *mut U8 }
    return release_bytes(raw)
}

// --- Block ----------------------------------------------------------------

pub fn block_new(address: *mut U8, size: Int) -> Block {
    return Block { address: address, size: size }
}

pub fn block_address(block: Block) -> *mut U8 {
    return block.address
}

pub fn block_size(block: Block) -> Int {
    return block.size
}

pub fn block_is_empty(block: Block) -> Bool {
    return block.address == none
}

pub fn block_release(block: Block) -> Int {
    let address: *mut U8 = block.address
    return release_bytes(address)
}
