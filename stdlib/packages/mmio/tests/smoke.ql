use std.mmio.read8 as read8
use std.mmio.read16 as read16
use std.mmio.read32 as read32
use std.mmio.write8 as write8
use std.mmio.write16 as write16
use std.mmio.write32 as write32

fn check(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    var failed = 0

    // 32 位访问：写回后既能在普通内存读里看到，也能用 read32 读回。
    var cell: Int = 0
    let cell_address: Int = (unsafe { &cell }) as Int
    write32(cell_address, 0x11223344 as U32)
    failed = failed + check(cell, 0x11223344)
    failed = failed + check(read32(cell_address) as Int, 0x11223344)
    write32(cell_address, 0xAABBCCDD as U32)
    failed = failed + check(read32(cell_address) as Int, 0xAABBCCDD)

    // 16 位访问（地址按 2 字节对齐）。
    var half: U16 = 0
    let half_address: Int = (unsafe { &half }) as Int
    write16(half_address, 0xBEEF as U16)
    failed = failed + check(read16(half_address) as Int, 0xBEEF)
    write16(half_address, 0x0102 as U16)
    failed = failed + check(read16(half_address) as Int, 0x0102)

    // 8 位访问：连续两次写读都必须生效（volatile，不做缓存/合并）。
    var byte: U8 = 0
    let byte_address: Int = (unsafe { &byte }) as Int
    write8(byte_address, 0x5A as U8)
    failed = failed + check(read8(byte_address) as Int, 0x5A)
    write8(byte_address, 0xA5 as U8)
    failed = failed + check(read8(byte_address) as Int, 0xA5)

    return failed
}
