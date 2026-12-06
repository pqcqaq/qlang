// S5.3-MMIO（ABI v1.5）的黄金 IR 输入：6 个 MMIO 符号只以 `declare` 出现，
// 地址一律按 QL `Int`（i64）传递，值宽度分别是 8/16/32 位。运行时语义
// （volatile 一次访问）不在这条 golden 里锁定，由 `crates/ql-runtime/src/mmio.rs`
// 的单测和 `project_run_s5_mmio.rs` 的宿主 smoke 验证。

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
