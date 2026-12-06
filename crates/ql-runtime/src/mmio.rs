//! 内存映射 I/O（S5.3-MMIO，ABI v1.5）。
//!
//! `std.mmio` 的 6 个自由函数直接落到本模块的 C-ABI 符号。实现只做**一次**
//! volatile 访问（`core::ptr::read_volatile` / `write_volatile`），既不复用
//! `std.atomic`，也不经过调度器：atomic 提供的是内存序，MMIO 提供的是
//! "每次访问都必须真的发生"，两者不是一回事（规范 B-01）。
//!
//! 本模块不依赖堆、线程局部或 OS 设施，因此 `hosted` 与 `bare` 两个 feature
//! 共用同一份实现，符号集合也完全相同；裸机上的 QEMU/设备链路（S5.3b）只需
//! 提供可访问的地址，不需要另写一套 ABI。
//!
//! # ABI（v1.5，6 个符号）
//!
//! | 符号 | C 签名 | 语义 |
//! | --- | --- | --- |
//! | `qlrt_mmio_read8` | `uint8_t (int64_t)` | 从地址读 1 字节 |
//! | `qlrt_mmio_read16` | `uint16_t (int64_t)` | 从地址读 2 字节 |
//! | `qlrt_mmio_read32` | `uint32_t (int64_t)` | 从地址读 4 字节 |
//! | `qlrt_mmio_write8` | `void (int64_t, uint8_t)` | 向地址写 1 字节 |
//! | `qlrt_mmio_write16` | `void (int64_t, uint16_t)` | 向地址写 2 字节 |
//! | `qlrt_mmio_write32` | `void (int64_t, uint32_t)` | 向地址写 4 字节 |
//!
//! 地址一律是 QL `Int`（i64）：地址在语言层不做指针运算，也不接受 `U32`
//! （32 位地址会被静默截断，规范把地址固定为 `Int`）。
//!
//! # 不变量
//!
//! 1. 每次调用恰好访问内存一次：`read_volatile` / `write_volatile` 不会被
//!    优化掉、合并或重排，也不带任何内存序承诺（需要同步时用 `std.atomic`）。
//! 2. 运行时不校验地址：传空指针、未映射地址或非自然对齐地址是调用方的
//!    UB。映射由驱动层建立（S5.3b 的 QEMU/裸机链路）。
//! 3. 访问宽度由符号决定：`*16` 要求 2 字节对齐、`*32` 要求 4 字节对齐。

/// 读 8 位设备/内存映射寄存器。
///
/// # Safety
///
/// `address` 必须指向一个当前可读、且至少 1 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_read8(address: i64) -> u8 {
    // SAFETY: 调用方按契约保证地址有效；volatile 访问只发生一次。
    unsafe { core::ptr::read_volatile(address as *const u8) }
}

/// 读 16 位设备/内存映射寄存器。
///
/// # Safety
///
/// `address` 必须 2 字节对齐，并指向一个当前可读、至少 2 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_read16(address: i64) -> u16 {
    // SAFETY: 调用方按契约保证地址有效且 2 字节对齐；volatile 访问只发生一次。
    unsafe { core::ptr::read_volatile(address as *const u16) }
}

/// 读 32 位设备/内存映射寄存器。
///
/// # Safety
///
/// `address` 必须 4 字节对齐，并指向一个当前可读、至少 4 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_read32(address: i64) -> u32 {
    // SAFETY: 调用方按契约保证地址有效且 4 字节对齐；volatile 访问只发生一次。
    unsafe { core::ptr::read_volatile(address as *const u32) }
}

/// 向 8 位设备/内存映射寄存器写入。
///
/// # Safety
///
/// `address` 必须指向一个当前可写、且至少 1 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_write8(address: i64, value: u8) {
    // SAFETY: 调用方按契约保证地址有效；volatile 访问只发生一次。
    unsafe { core::ptr::write_volatile(address as *mut u8, value) }
}

/// 向 16 位设备/内存映射寄存器写入。
///
/// # Safety
///
/// `address` 必须 2 字节对齐，并指向一个当前可写、至少 2 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_write16(address: i64, value: u16) {
    // SAFETY: 调用方按契约保证地址有效且 2 字节对齐；volatile 访问只发生一次。
    unsafe { core::ptr::write_volatile(address as *mut u16, value) }
}

/// 向 32 位设备/内存映射寄存器写入。
///
/// # Safety
///
/// `address` 必须 4 字节对齐，并指向一个当前可写、至少 4 字节有效映射的地址。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qlrt_mmio_write32(address: i64, value: u32) {
    // SAFETY: 调用方按契约保证地址有效且 4 字节对齐；volatile 访问只发生一次。
    unsafe { core::ptr::write_volatile(address as *mut u32, value) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 运行时符号的 C ABI 宽度必须与 `std.mmio` 的 `.qi` 声明一致：地址 i64，
    /// 值宽度 8/16/32 位。用函数指针类型锁住签名，避免以后悄悄改宽度。
    #[test]
    fn abi_widths_are_frozen() {
        let _: unsafe extern "C" fn(i64) -> u8 = qlrt_mmio_read8;
        let _: unsafe extern "C" fn(i64) -> u16 = qlrt_mmio_read16;
        let _: unsafe extern "C" fn(i64) -> u32 = qlrt_mmio_read32;
        let _: unsafe extern "C" fn(i64, u8) = qlrt_mmio_write8;
        let _: unsafe extern "C" fn(i64, u16) = qlrt_mmio_write16;
        let _: unsafe extern "C" fn(i64, u32) = qlrt_mmio_write32;
    }

    #[test]
    fn byte_access_roundtrips() {
        let mut cell: u8 = 0;
        let address = core::ptr::addr_of_mut!(cell) as i64;
        unsafe {
            qlrt_mmio_write8(address, 0xA5);
        }
        assert_eq!(cell, 0xA5, "write8 must land in memory");
        assert_eq!(unsafe { qlrt_mmio_read8(address) }, 0xA5);
    }

    #[test]
    fn halfword_access_roundtrips() {
        let mut cell: u16 = 0;
        let address = core::ptr::addr_of_mut!(cell) as i64;
        unsafe {
            qlrt_mmio_write16(address, 0xBEEF);
        }
        assert_eq!(cell, 0xBEEF, "write16 must land in memory");
        assert_eq!(unsafe { qlrt_mmio_read16(address) }, 0xBEEF);
    }

    #[test]
    fn word_access_roundtrips() {
        let mut cell: u32 = 0;
        let address = core::ptr::addr_of_mut!(cell) as i64;
        unsafe {
            qlrt_mmio_write32(address, 0x1122_3344);
        }
        assert_eq!(cell, 0x1122_3344, "write32 must land in memory");
        assert_eq!(unsafe { qlrt_mmio_read32(address) }, 0x1122_3344);
    }

    /// 每次 `write` 都必须真的写、每次 `read` 都必须真的读：循环里连续三次
    /// 访问看到的必须是刚刚写入的值，不能被缓存或合并。
    #[test]
    fn consecutive_accesses_are_not_cached() {
        let mut cell: u32 = 0;
        let address = core::ptr::addr_of_mut!(cell) as i64;
        for value in [0x0000_0001, 0x0000_0F0F, 0xFFFF_FFFE] {
            unsafe {
                qlrt_mmio_write32(address, value);
            }
            assert_eq!(unsafe { qlrt_mmio_read32(address) }, value);
        }
    }
}
