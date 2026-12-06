package std.mmio

// 内存映射 I/O（S5.3-MMIO，ABI v1.5）。
//
// 6 个自由函数直接绑定运行时的 `qlrt_mmio_*` C-ABI，语义是**一次 volatile
// 访问**：读/写各恰好发生一次，不会被编译器优化掉、合并或重排。这与
// `std.atomic` 不同——atomic 提供内存序，MMIO 提供"访问必须真的到达设备"
// 的保证（规范 B-01）；需要两者时显式组合，不要互相替代。
//
// 地址一律用 `Int` 传递：地址在语言层不做指针运算，也不接受 `U32`（32 位
// 地址会被静默截断）。取地址本身仍需要 `unsafe` 块，例如：
//
//     var register: U32 = 0
//     let address: Int = unsafe { &register } as Int
//     write32(address, 0x11223344 as U32)
//
// 运行时不校验地址：空指针、未映射地址或非自然对齐地址是调用方的 UB；映射
// 由驱动层建立（S5.3b 的 QEMU/裸机链路）。访问宽度由函数名决定：`*16` 要求
// 2 字节对齐，`*32` 要求 4 字节对齐。

extern "c" {
    fn qlrt_mmio_read8(address: Int) -> U8
    fn qlrt_mmio_read16(address: Int) -> U16
    fn qlrt_mmio_read32(address: Int) -> U32
    fn qlrt_mmio_write8(address: Int, value: U8) -> Void
    fn qlrt_mmio_write16(address: Int, value: U16) -> Void
    fn qlrt_mmio_write32(address: Int, value: U32) -> Void
}

/// 从 `address` 读 1 字节；每次调用恰好访问一次内存（volatile）。
pub fn read8(address: Int) -> U8 {
    return qlrt_mmio_read8(address)
}

/// 从 `address` 读 2 字节；`address` 必须 2 字节对齐。
pub fn read16(address: Int) -> U16 {
    return qlrt_mmio_read16(address)
}

/// 从 `address` 读 4 字节；`address` 必须 4 字节对齐。
pub fn read32(address: Int) -> U32 {
    return qlrt_mmio_read32(address)
}

/// 向 `address` 写 1 字节；每次调用恰好访问一次内存（volatile）。
pub fn write8(address: Int, value: U8) -> Void {
    qlrt_mmio_write8(address, value)
}

/// 向 `address` 写 2 字节；`address` 必须 2 字节对齐。
pub fn write16(address: Int, value: U16) -> Void {
    qlrt_mmio_write16(address, value)
}

/// 向 `address` 写 4 字节；`address` 必须 4 字节对齐。
pub fn write32(address: Int, value: U32) -> Void {
    qlrt_mmio_write32(address, value)
}
