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
// Consumers of a generic function must also import the concrete helpers its body
// references (`alloc_bytes`, `alloc_zeroed_bytes`, `realloc_bytes`,
// `release_bytes`) — exactly like `std.array`'s `vec_alloc`/`vec_release`.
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

pub fn alloc_bytes(bytes: Int) -> *mut U8 {
    return unsafe { malloc(bytes) }
}

pub fn alloc_zeroed_bytes(count: Int, bytes: Int) -> *mut U8 {
    return unsafe { calloc(count, bytes) }
}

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
