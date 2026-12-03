package std.memory

// Heap allocation primitives.
//
// A generic body reaches the consuming package by being copied there, and its
// `extern "c"` block is carried along with the copy, so a generic body may
// name `malloc` directly (measured 2026-12-04). What is still not carried
// is a call to a PRIVATE helper of this package: the copied body then fails
// in the consumer with `unresolved value`, so the generic forms below keep
// their bodies free of calls to private helpers. The `*_bytes` functions are
// therefore not a bridge requirement any more, just the untyped layer of this
// package; a consumer imports only the generic entry points it calls.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
    fn calloc(count: Int, bytes: Int) -> *mut U8
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
    fn memset(target: *mut U8, value: Int, bytes: Int) -> *mut U8
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8
    fn memmove(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8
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
    return unsafe {
        malloc(bytes)
    }
}

pub fn alloc_zeroed_bytes(count: Int, bytes: Int) -> *mut U8 {
    return unsafe {
        calloc(count, bytes)
    }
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
    return unsafe {
        realloc(block, bytes)
    }
}

pub fn release_bytes(block: *mut U8) -> Int {
    unsafe {
        free(block);
    }
    return 0
}

// --- typed elements -------------------------------------------------------
//
// `sizeof(T)` is a language builtin that folds to an integer constant, so the
// typed layer asks the compiler for the element size instead of reading it off
// pointer arithmetic on a caller-supplied witness pointer. The constant comes
// from the same layout pass the backend uses to store a `T`, so a struct's
// element size cannot drift from how it is laid out.
//
// The old `type_size[T](witness: *mut T)` wrapper is gone outright. A
// zero-argument generic function cannot have its `T` inferred at a call site
// (the language has no explicit type arguments there), so it could not have
// survived the `witness` parameter's removal, and callers now write
// `sizeof(T)` in their own generic code.

/// `count` elements of `T` on the heap, `null` on failure.
pub fn alloc[T](count: Int) -> *mut T {
    let raw: *mut U8 = alloc_bytes(sizeof(T) * count)
    return unsafe {
        raw as *mut T
    }
}

/// `count` zeroed elements of `T` on the heap, `null` on failure.
pub fn alloc_zeroed[T](count: Int) -> *mut T {
    let raw: *mut U8 = alloc_zeroed_bytes(count, sizeof(T))
    return unsafe {
        raw as *mut T
    }
}

pub fn release[T](pointer: *mut T) -> Int {
    let raw: *mut U8 = unsafe {
        pointer as *mut U8
    }
    return release_bytes(raw)
}

pub fn read[T](pointer: *mut T) -> T {
    return unsafe {
        *pointer
    }
}

pub fn write[T](pointer: *mut T, value: T) -> Int {
    unsafe {
        *pointer = value;
    }
    return 0
}

// --- Box[T] ---------------------------------------------------------------

pub fn box_new[T](value: T) -> Box[T] {
    let raw: *mut U8 = alloc_bytes(sizeof(T))
    let pointer: *mut T = unsafe {
        raw as *mut T
    }
    unsafe {
        *pointer = value;
    }
    return Box { pointer: pointer }
}

pub fn box_get[T](boxed: Box[T]) -> T {
    let pointer: *mut T = boxed.pointer
    return unsafe {
        *pointer
    }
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
    let raw: *mut U8 = unsafe {
        pointer as *mut U8
    }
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
