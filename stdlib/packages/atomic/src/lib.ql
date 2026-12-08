package std.atomic

// 原子单元（atomic cell），S4.0 ABI v1.3。
//
// 语言没有内建原子类型，也没有 `&self.field` 取址：所以每个原子对象在堆上
// 分配一格 8 字节对齐的单元，结构体只保存 `cell: *mut U8`，`&self` 方法
// 直接读指针字段即可（与 array Vec 的堆指针同款做法）。
//
// 内存序用 `Int` 传入 ABI：0=relaxed、1=acquire、2=release、3=acq_rel、
// 4=seq_cst。便捷方法默认 seq_cst（与 Rust 的 Atomic*::load/store 默认一致，
// 也是最保守的选择）；需要更弱的内存序时用 `*_with(order)`。
//
// 内存序约束（运行时校验，非法组合会 trap）：
// - fence 接受全部五档：0=relaxed 合法且为 no-op（C++ `atomic_thread_fence` 语义），
//   1..=4 映射到对应栅栏；
// - load 只接受 relaxed/acquire/seq_cst；
// - store 只接受 relaxed/release/seq_cst；
// - compare_exchange 的失败序不能强于成功序，且不能是 release/acq_rel。
//
// 单元不提供 volatile 语义：MMIO 属 S5（规范 B-01），atomic != volatile。

extern "c" {
    fn qlrt_atomic_alloc(bytes: Int) -> *mut U8
    fn qlrt_atomic_free(cell: *mut U8) -> Void
    fn qlrt_atomic_load_i64(cell: *mut U8, order: Int) -> Int
    fn qlrt_atomic_store_i64(cell: *mut U8, value: Int, order: Int) -> Void
    fn qlrt_atomic_fetch_add_i64(cell: *mut U8, delta: Int, order: Int) -> Int
    fn qlrt_atomic_compare_exchange_i64(
        cell: *mut U8,
        expected: Int,
        desired: Int,
        success: Int,
        failure: Int,
    ) -> Int
    fn qlrt_atomic_load_u8(cell: *mut U8, order: Int) -> U8
    fn qlrt_atomic_store_u8(cell: *mut U8, value: U8, order: Int) -> Void
    fn qlrt_atomic_load_ptr(cell: *mut U8, order: Int) -> *mut U8
    fn qlrt_atomic_store_ptr(cell: *mut U8, value: *mut U8, order: Int) -> Void
    fn qlrt_atomic_fence(order: Int) -> Void
}

// 内存序常量用函数而不是 `pub const`：S4.0 的 LLVM 后端还不支持跨包
// 导入值的降级（"imported value lowering"），而导入函数可以正常桥接。
// 数值本身是 ABI v1.3 约定：0=relaxed、1=acquire、2=release、3=acq_rel、4=seq_cst。

/// 松弛序：只保证原子性，不建立 happens-before。
pub fn order_relaxed() -> Int {
    return 0
}

/// 获取序：后续读可见此前 release 写的一切。
pub fn order_acquire() -> Int {
    return 1
}

/// 释放序：此前写对后续 acquire 读可见。
pub fn order_release() -> Int {
    return 2
}

/// 获取-释放序。
pub fn order_acq_rel() -> Int {
    return 3
}

/// 顺序一致：全局单一总序，默认。
pub fn order_seq_cst() -> Int {
    return 4
}

/// 分配一格原子单元（非泛型包装，供泛型方法体跨包桥接使用）。
pub fn atomic_alloc_raw(bytes: Int) -> *mut U8 {
    return qlrt_atomic_alloc(bytes)
}

/// 释放原子单元；释放后句柄失效。
pub fn atomic_free_raw(cell: *mut U8) -> Void {
    qlrt_atomic_free(cell)
}

/// 64 位加载。
pub fn atomic_load_i64_raw(cell: *mut U8, order: Int) -> Int {
    return qlrt_atomic_load_i64(cell, order)
}

/// 64 位存储。
pub fn atomic_store_i64_raw(cell: *mut U8, value: Int, order: Int) -> Void {
    qlrt_atomic_store_i64(cell, value, order)
}

/// 64 位原子加，返回**旧值**。
pub fn atomic_fetch_add_i64_raw(cell: *mut U8, delta: Int, order: Int) -> Int {
    return qlrt_atomic_fetch_add_i64(cell, delta, order)
}

/// 64 位比较交换，返回交换前的值；等于 `expected` 表示交换成功。
pub fn atomic_compare_exchange_i64_raw(
    cell: *mut U8,
    expected: Int,
    desired: Int,
    success: Int,
    failure: Int,
) -> Int {
    return qlrt_atomic_compare_exchange_i64(cell, expected, desired, success, failure)
}

/// 8 位加载。
pub fn atomic_load_u8_raw(cell: *mut U8, order: Int) -> U8 {
    return qlrt_atomic_load_u8(cell, order)
}

/// 8 位存储。
pub fn atomic_store_u8_raw(cell: *mut U8, value: U8, order: Int) -> Void {
    qlrt_atomic_store_u8(cell, value, order)
}

/// 指针加载。
pub fn atomic_load_ptr_raw(cell: *mut U8, order: Int) -> *mut U8 {
    return qlrt_atomic_load_ptr(cell, order)
}

/// 指针存储。
pub fn atomic_store_ptr_raw(cell: *mut U8, value: *mut U8, order: Int) -> Void {
    qlrt_atomic_store_ptr(cell, value, order)
}

/// 栅栏：只影响排序，不读写数据。
///
/// `0`（relaxed）合法且是 no-op（与 C++ 的 `atomic_thread_fence(Relaxed)` 一致）；
/// `1..=4` 映射到对应栅栏。非法序（`<0` 或 `>4`）按运行时契约 trap，不静默降级。
pub fn atomic_fence_raw(order: Int) -> Void {
    qlrt_atomic_fence(order)
}

/// 可原子读写的整数。
pub struct AtomicInt {
    cell: *mut U8,
}

impl AtomicInt {
    /// 分配并初始化一个整数原子单元。
    pub fn new(initial: Int) -> AtomicInt {
        let cell: *mut U8 = atomic_alloc_raw(8)
        atomic_store_i64_raw(cell, initial, order_seq_cst())
        return AtomicInt { cell: cell }
    }

    /// 加载（seq_cst）。
    pub fn load(&self) -> Int {
        return atomic_load_i64_raw(self.cell, order_seq_cst())
    }

    /// 按指定内存序加载。
    pub fn load_with(&self, order: Int) -> Int {
        return atomic_load_i64_raw(self.cell, order)
    }

    /// 存储（seq_cst）。
    pub fn store(&self, value: Int) -> Void {
        atomic_store_i64_raw(self.cell, value, order_seq_cst())
    }

    /// 按指定内存序存储。
    pub fn store_with(&self, value: Int, order: Int) -> Void {
        atomic_store_i64_raw(self.cell, value, order)
    }

    /// 原子加，返回旧值（seq_cst）。
    pub fn fetch_add(&self, delta: Int) -> Int {
        return atomic_fetch_add_i64_raw(self.cell, delta, order_seq_cst())
    }

    /// 按指定内存序原子加，返回旧值。
    pub fn fetch_add_with(&self, delta: Int, order: Int) -> Int {
        return atomic_fetch_add_i64_raw(self.cell, delta, order)
    }

    /// 比较交换，返回交换前的值；返回值等于 `expected` 表示成功（seq_cst）。
    pub fn compare_exchange(&self, expected: Int, desired: Int) -> Int {
        return atomic_compare_exchange_i64_raw(
            self.cell,
            expected,
            desired,
            order_seq_cst(),
            order_seq_cst(),
        )
    }

    /// 按指定成功序/失败序比较交换，返回交换前的值。
    pub fn compare_exchange_with(
        &self,
        expected: Int,
        desired: Int,
        success: Int,
        failure: Int,
    ) -> Int {
        return atomic_compare_exchange_i64_raw(self.cell, expected, desired, success, failure)
    }

    /// 释放原子单元。
    pub fn free(move self) -> Void {
        atomic_free_raw(self.cell)
    }
}

/// 可原子读写的布尔值。
pub struct AtomicBool {
    cell: *mut U8,
}

impl AtomicBool {
    /// 分配并初始化一个布尔原子单元。
    pub fn new(initial: Bool) -> AtomicBool {
        let cell: *mut U8 = atomic_alloc_raw(1)
        var byte: U8 = 0
        if initial {
            byte = 1
        }
        atomic_store_u8_raw(cell, byte, order_seq_cst())
        return AtomicBool { cell: cell }
    }

    /// 加载（seq_cst）。
    pub fn load(&self) -> Bool {
        return (atomic_load_u8_raw(self.cell, order_seq_cst()) as Int) != 0
    }

    /// 按指定内存序加载。
    pub fn load_with(&self, order: Int) -> Bool {
        return (atomic_load_u8_raw(self.cell, order) as Int) != 0
    }

    /// 存储（seq_cst）。
    pub fn store(&self, value: Bool) -> Void {
        var byte: U8 = 0
        if value {
            byte = 1
        }
        atomic_store_u8_raw(self.cell, byte, order_seq_cst())
    }

    /// 按指定内存序存储。
    pub fn store_with(&self, value: Bool, order: Int) -> Void {
        var byte: U8 = 0
        if value {
            byte = 1
        }
        atomic_store_u8_raw(self.cell, byte, order)
    }

    /// 释放原子单元。
    pub fn free(move self) -> Void {
        atomic_free_raw(self.cell)
    }
}

/// 可原子读写的裸指针（`T` 是指针指向的元素类型）。
pub struct AtomicPtr[T] {
    cell: *mut U8,
}

impl[T] AtomicPtr[T] {
    /// 分配并初始化一个指针原子单元。
    pub fn new(initial: *mut T) -> AtomicPtr[T] {
        let cell: *mut U8 = atomic_alloc_raw(8)
        atomic_store_ptr_raw(cell, initial as *mut U8, order_seq_cst())
        return AtomicPtr { cell: cell }
    }

    /// 加载（seq_cst）。
    pub fn load(&self) -> *mut T {
        return atomic_load_ptr_raw(self.cell, order_seq_cst()) as *mut T
    }

    /// 按指定内存序加载。
    pub fn load_with(&self, order: Int) -> *mut T {
        return atomic_load_ptr_raw(self.cell, order) as *mut T
    }

    /// 存储（seq_cst）。
    pub fn store(&self, value: *mut T) -> Void {
        atomic_store_ptr_raw(self.cell, value as *mut U8, order_seq_cst())
    }

    /// 按指定内存序存储。
    pub fn store_with(&self, value: *mut T, order: Int) -> Void {
        atomic_store_ptr_raw(self.cell, value as *mut U8, order)
    }

    /// 释放原子单元。
    pub fn free(move self) -> Void {
        atomic_free_raw(self.cell)
    }
}

/// 处理器级栅栏；`order` 语义同 load/store 的取值。
///
/// `0`（relaxed）是合法的 no-op（C++ `atomic_thread_fence(Relaxed)` 语义），
/// `1..=4` 分别映射到 acquire/release/acq_rel/seq_cst 栅栏。非法序（`<0` 或 `>4`）
/// 与其它原子入口一致：运行时 trap 成可读诊断，不静默降级、也不 panic。
pub fn fence(order: Int) -> Void {
    qlrt_atomic_fence(order)
}
