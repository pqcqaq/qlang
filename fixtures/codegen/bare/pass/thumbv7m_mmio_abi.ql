// S5.3-MMIO（ABI v1.5）的 thumbv7m 黄金 IR 输入：32 位指针目标上，6 个
// `qlrt_mmio_*` 符号仍以 `declare` 出现，地址一律按 QL `Int`（i64）传递，
// 值宽度分别是 8/16/32 位。与宿主金样 tests/codegen/pass/mmio_abi.ll 的差别
// 只有 triple/datalayout（S5.0 起宿主 IR 逐字节不变的约定不适用于本文件）。
// volatile 的一次访问语义不在这条 golden 里锁定，由 runtime 单测与 QEMU/宿主
// smoke 验证；裸机侧真实设备读写属 S5.3b。

extern "c" {
    fn qlrt_mmio_read8(address: Int) -> U8
    fn qlrt_mmio_read16(address: Int) -> U16
    fn qlrt_mmio_read32(address: Int) -> U32
    fn qlrt_mmio_write8(address: Int, value: U8) -> Void
    fn qlrt_mmio_write16(address: Int, value: U16) -> Void
    fn qlrt_mmio_write32(address: Int, value: U32) -> Void
}

fn main() -> Int {
    var cell: Int = 0
    let address: Int = (unsafe { &cell }) as Int
    qlrt_mmio_write8(address, 0x12 as U8)
    qlrt_mmio_write16(address, 0x1234 as U16)
    qlrt_mmio_write32(address, 0x12345678 as U32)
    let low: Int = qlrt_mmio_read8(address) as Int
    let middle: Int = qlrt_mmio_read16(address) as Int
    let word: Int = qlrt_mmio_read32(address) as Int
    return low + middle + word
}