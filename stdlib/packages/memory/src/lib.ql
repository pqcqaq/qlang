package std.memory

// Heap allocation primitives.
//
// A generic body reaches the consuming package by being copied there, and its
// `extern "c"` block is carried along with the copy, so a generic body may
// name `malloc` directly (measured 2026-12-04). A copy also carries the
// calls a generic body makes to a private helper of this package: `gcopy`
// copies the helper too when the consumer does not import it, so a generic
// form here may call `malloc`/`free` or a private or public sibling alike.
// What a copy cannot carry is a TYPE the consumer cannot resolve: a generic
// body that names a private struct fails there with `unresolved type`, so a
// type named by a generic body must be `pub`. The `*_bytes` functions below
// are the untyped floor of the package; a consumer imports only the generic
// entry points it calls.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
    fn calloc(count: Int, bytes: Int) -> *mut U8
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
    // 所有权闸门用到的两个 Win32 入口集中声明在这里：io / array 两个包只调用
    // 下面的 `block_is_owned`，不再各自重复 extern 声明（见该函数的注释）。
    fn GetProcessHeap() -> *mut U8
    fn HeapValidate(heap: *mut U8, flags: Int, block: *const U8) -> Int
}

/// A raw heap buffer that remembers how many bytes it owns.
///
/// Both fields are `pub`, so a caller reads `block.address` / `block.size`
/// directly: this package used to export `block_address` / `block_size` /
/// `block_is_empty`, and a field read says the same thing in one term.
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

// --- 所有权闸门 --------------------------------------------------------------
//
// 为什么需要它：Qlang 的 `String` 是 16 字节的 `{ ptr, len }` 纯数据值，没有
// 所有权标记，也没有析构函数。字符串字面量被代码生成发射成模块的**只读静态
// 常量**（`private unnamed_addr constant`，见
// `crates/ql-codegen-llvm/src/emitter.rs`），它的 `cell()` 非空，却不是堆块。
// 对这样的指针调用 CRT 的 `free`，会在 `free` 内部触发 UCRT 堆管理器异常，
// 进程以 0xC0000374（STATUS_HEAP_CORRUPTION）终止——调用方连返回值都拿不到。
// 同一个失效路径也覆盖 double free：第二次释放一个已经释放的块同样直接崩。
// 因此 `free_string`（std.io）、`release_bytes` / `release` / `box_release` /
// `block_release`（std.memory）、`vec_release`（std.array）这 6 个公开释放
// 入口，以及转发到 `vec_release` 的 `Vec.free` 方法，在真正 `free` 之前
// 统一调用本函数做闸门。
//
// 闸门怎么工作：`HeapValidate(GetProcessHeap(), 0, block)` 只查询指定块，不
// 遍历整个堆；对空指针、静态区地址、栈地址、已释放块、块内错位地址都安全地
// 返回 0。返回 1 才表示"这是本进程堆里仍然存活的块"。
//
// fail-closed 的含义：只要查不出"这是本进程堆的存活块"，释放入口就返回非零
// 状态并且**完全不碰内存**（既不 `free` 也不写）。宁可拒绝一次合法释放（调用
// 方看到非零码），也绝不让一次所有权错误把进程带走。返回 0 = 已释放；
// 返回 1 = 拒绝，内存未动。
//
// 两个已知限制（必须如实保留）：
//   1. Win32 专属：`HeapValidate` / `GetProcessHeap` 来自 kernel32，当前唯一
//      target 是 `x86_64-pc-windows-msvc`；跨平台必须换成对应平台的"存活块"
//      查询（glibc 的 `malloc_usable_size` 对非法指针同样会崩，不能照搬）。
//   2. 挡不住 ABA：地址 A 的块被释放后，同一地址又被重新分配成一个新块，此时
//      拿旧指针来释放，`HeapValidate` 看到的是存活块，会放行。它回答的是
//      "这个地址现在是活块吗"，不是"这个指针是不是当初那个块"。要根治需要把
//      所有权写进类型（非复制 `String` + `Drop`），那是另一项工作。
//
// 调用方契约：`block` 只有在来自 `malloc`/`calloc`/`realloc` 家族时有意义；
// 本函数不释放任何东西，返回 1 = 存活堆块，0 = 不是（含空指针）。
pub fn block_is_owned(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    let heap: *mut U8 = GetProcessHeap()
    return HeapValidate(heap, 0, block)
}

/// Releases a block of this package's allocator. `0` = freed (or `block` was
/// null); a non-zero status means the block was **refused**: it is not a live
/// block of the process heap (a string literal, a stack address, an already
/// released block, or a pointer into the middle of a block), and no memory was
/// touched. Freeing such a block used to corrupt the UCRT heap and kill the
/// process with 0xC0000374; see `block_is_owned` for why and for the limits.
pub fn release_bytes(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    let owned: Int = block_is_owned(block)
    if owned == 0 {
        return 1
    }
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

/// `release_bytes` for a typed pointer; `0` = freed, non-zero = refused (the
/// pointer is not a live block of the process heap, memory untouched).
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

/// `release_bytes` for a `box_new` payload; `0` = freed, non-zero = refused
/// (the payload pointer is not a live block of the process heap, untouched).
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

/// `release_bytes` for a `Block`; `0` = freed, non-zero = refused (the address
/// is not a live block of the process heap, untouched). `block_new` is a public
/// constructor, so a caller can hand it any address, including a literal's
/// `cell()`; the refusal happens here rather than in UCRT's `free`.
pub fn block_release(block: Block) -> Int {
    let address: *mut U8 = block.address
    return release_bytes(address)
}
