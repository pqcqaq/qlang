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
///
/// 所有权契约见下方 `--- Box[T] 所有权契约 ---`；简短版：`Box` 是载荷的唯一
/// 所有者，`box_get` 只借、`box_take`/`box_take_default` 恰好搬出一次、
/// `box_free` 恰好析构一次。`Box` 结构体本身可复制（只有 `*mut T` 字段），
/// 所以复制一个 `Box` 值只复制指针、不复制载荷。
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

// --- Box[T] 所有权契约 ------------------------------------------------------
//
// `Box[T]` 是载荷块的**唯一所有者**，但 `Box[T]` 自己仍是可复制的纯数据值
// （只有一个 `*mut T` 字段，没有 `impl Drop`）。由此定下四条契约：
//
//   1. `box_new` 是唯一创建入口：它把 `value` 的所有权搬进堆块，之后由 `Box`
//      负责归还。复制一个 `Box` 值只复制指针、**不**复制载荷，所以同一块
//      只能被消费（`box_free` / `box_take`）一次。
//   2. `box_get` 只**借用**载荷，返回 `*mut T`（读写由调用方 `unsafe` 决定）。
//      它**不**按值返回 `T`：位拷贝对带析构的 `T` 会凭空多出一个所有者
//      （p03：`Box[Leaf]` 被读一次就 double-owner，日志里只有一次析构）。
//      借出的指针只在 `Box` 未被消费期间有效。
//   3. 消费 `Box` 只有两条正确的路：
//      - `box_take` 把载荷**搬出**（所有权恰好转移一次）后释放空块；
//      - `box_free` 先让载荷析构**恰好一次**再释放块；块已释放或不是本进程
//        堆块时返回 1，既不碰内存也**不**析构载荷（因此没有 double-drop，
//        也没有 double-free）。
//      `box_take_default` 是"换而不是拿空"：旧载荷所有权交出、`fallback`
//      写回同一个槽位，`Box` 继续有效并拥有 `fallback`。
//   4. 被消费过的 `Box` 值立即失效：再对它调用 `box_get`/`box_take`/
//      `box_free` 是调用方错误。可复制的 `Box` 没有 `move` 检查可依赖，这条
//      只能由文档与用例约束（第二次 `box_free` 由闸门拒绝，不会 double-drop）。
//
// 为什么不是 `impl Drop for Box[T]`：泛型 Drop 需要编译器侧实例登记与跨包
// 析构 glue（见 docs/design/destructors.md §10），本轮不碰编译器 ABI 与
// `.qi` 结构，只把**库层**的所有权约定写成可检查的手动入口。等语言级 Drop
// 落地后，`box_get` 的借用语义与 `box_take`/`box_take_default` 可原样保留，
// `box_free` 会被析构函数取代。
//
// 这四条契约的验收在 `tests/smoke.ql` 的 `box_ownership_level`（带 `Drop` 的
// 载荷把每次析构编码进日志，并直接用 `block_is_owned` 走 `HeapValidate`
// 断言 get/set/take/free 序列之后进程仍存活）与项目示例
// `ramdon_tests/executable_examples/176_memory_box_ownership`。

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

/// 借用载荷：返回指向 `Box` 内部槽位的裸指针，**不**返回值、**不**拷贝 `T`。
/// 调用方读它要 `unsafe`（`unsafe { *box_get(boxed) }`），写它同理；借出的
/// 指针在 `boxed` 被 `box_free`/`box_take` 消费后立即失效。
pub fn box_get[T](boxed: Box[T]) -> *mut T {
    return boxed.pointer
}

/// 覆盖载荷：先把旧值**搬进 `T` 局部**让它析构，再把 `value` 写入槽位。
/// 直接 `*pointer = value` 会漏掉旧值的析构（p04：`Box[Leaf]` 覆盖时旧叶
/// 泄漏）；`if true` 块只为了让旧值的掉落发生在写回之前（与 `Vec.set` 同款，
/// 见 `stdlib/packages/array/src/lib.ql` 的 `set`）。
pub fn box_set[T](boxed: Box[T], value: T) -> Int {
    let pointer: *mut T = boxed.pointer
    if true {
        let old: T = unsafe {
            *pointer
        }
    }
    unsafe {
        *pointer = value;
    }
    return 0
}

/// 把载荷**搬出**并释放空块：载荷所有权恰好转移一次给返回值，本函数**不**
/// 再析构载荷（否则就是 double-drop）。返回后 `boxed` 失效、块已归还。
pub fn box_take[T](boxed: Box[T]) -> T {
    let pointer: *mut T = boxed.pointer
    let value: T = unsafe {
        *pointer
    }
    let raw: *mut U8 = unsafe {
        pointer as *mut U8
    }
    release_bytes(raw)
    return value
}

/// 取出当前载荷并把 `fallback` 写回同一个槽位：旧值所有权交给返回值
/// （恰好转移一次，本函数不析构它），`Box` 继续有效并拥有 `fallback`。
pub fn box_take_default[T](boxed: Box[T], fallback: T) -> T {
    let pointer: *mut T = boxed.pointer
    let old: T = unsafe {
        *pointer
    }
    unsafe {
        *pointer = fallback;
    }
    return old
}

/// 析构载荷**一次**后释放块：`0` = 已释放，非零 = 拒绝（块不是本进程堆的
/// 存活块），此时内存未动、载荷**没有**被析构。第二次 `box_free` 因此返回 1
/// 而不是 double-drop / double-free。拥有型载荷用本入口；`box_release` 是
/// 它的旧名（等价），裸 `release_bytes` 只释放块、不析构载荷。
pub fn box_free[T](boxed: Box[T]) -> Int {
    let pointer: *mut T = boxed.pointer
    let raw: *mut U8 = unsafe {
        pointer as *mut U8
    }
    if block_is_owned(raw) == 0 {
        return 1
    }
    if true {
        let value: T = unsafe {
            *pointer
        }
    }
    unsafe {
        free(raw);
    }
    return 0
}

/// `box_free` 的旧名，行为完全一致（析构载荷一次 + 存活块闸门 + 释放块）。
/// 保留它只为既有调用点与 `.qi` 消费方不必同步改名；新代码用 `box_free`。
///
/// 注意：这里**重复一遍** `box_free` 的函数体，而不是 `return box_free(boxed)`。
/// 泛型函数体被复制进消费包时，它调用的同包**泛型**兄弟函数要再经一层
/// gcopy 实例化桥；本包没有已实测的"泛型体调泛型兄弟"形状，重复 12 行
/// 换来跨包行为与包内完全一致（`box_free` 体只调非泛型的 `block_is_owned`
/// 与被携带的 `free`，这个形状已实测可用）。
pub fn box_release[T](boxed: Box[T]) -> Int {
    let pointer: *mut T = boxed.pointer
    let raw: *mut U8 = unsafe {
        pointer as *mut U8
    }
    if block_is_owned(raw) == 0 {
        return 1
    }
    if true {
        let value: T = unsafe {
            *pointer
        }
    }
    unsafe {
        free(raw);
    }
    return 0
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
