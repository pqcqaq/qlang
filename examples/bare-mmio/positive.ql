// S5.3b1 验收样本：裸机 MMIO 正面用例（QEMU mps2-an385，CMSDK APB UART0）。
//
// 单文件模式不能 import std.mmio，因此直接声明 qlrt_mmio_* 的 C 入口；
// 这正是平台 ABI 的公开面（docs/design/platforms.md §5.3a）。
//
// 期望：串口输出 "QLANG-MMIO-OK\n"，退出码 42。
// 为什么回读两个寄存器：只写不读无法区分“写被丢弃”和“写成功”——
// UART0 CTRL.TX_EN 回读证明写通道真的落到设备；PID0 是只读标识寄存器，
// 回读值 0x21 证明我们读写的是 QEMU 映射的 CMSDK UART，而不是被静默吞掉。
extern "c" {
    fn qlrt_mmio_write32(address: Int, value: U32) -> Void
    fn qlrt_mmio_read32(address: Int) -> U32
}

// 0x40004000 DATA / 0x40004008 CTRL / 0x40004FE0 PID0
fn put_byte(byte: U32) -> Void {
    qlrt_mmio_write32(0x40004000, byte)
}

fn main() -> Int {
    // CMSDK APB UART：CTRL 的 TX_EN 是 bit0，不置位时 DATA 写入会被丢弃。
    qlrt_mmio_write32(0x40004008, 1 as U32)

    put_byte(0x51 as U32) // Q
    put_byte(0x4C as U32) // L
    put_byte(0x41 as U32) // A
    put_byte(0x4E as U32) // N
    put_byte(0x47 as U32) // G
    put_byte(0x2D as U32) // -
    put_byte(0x4D as U32) // M
    put_byte(0x4D as U32) // M
    put_byte(0x49 as U32) // I
    put_byte(0x4F as U32) // O
    put_byte(0x2D as U32) // -
    put_byte(0x4F as U32) // O
    put_byte(0x4B as U32) // K
    put_byte(0x0A as U32) // \n

    let ctrl: U32 = qlrt_mmio_read32(0x40004008)
    let pid0: U32 = qlrt_mmio_read32(0x40004FE0)
    if ctrl == (1 as U32) {
        if pid0 == (0x21 as U32) {
            return 42
        }
    }
    return 7
}
