// S5.3b2 验收样本：.ql 源码端到端驱动 CMSDK APB Timer0 的真实设备中断。
//
// 与 positive.ql 的分工：那个样本只证明"MMIO 读写通道"能落到设备（UART 回读）；
// 这个样本证明"中断真的进 CPU"——寄存器编程由 .ql 发起，中断由设备经 NVIC 送达
// 向量表槽 24（platform/bare/timer0.c 的 Timer0_IRQHandler），ISR 计数后返回。
//
// 为什么这样切：语言层还没有 park/wake/IRQ 原语，向量槽只能指向固定的 C 函数；
// 但".ql 编寄存器 -> 设备拉中断 -> NVIC -> 向量 -> ISR 执行"这条硬件链路已经完整
// 经过。剩下"ISR 唤醒 parked fiber"那一段由平台 C 夹具覆盖（矩阵 isr-wake 组），
// 断言的是同一份 timer0.c 与向量表，不是另一套代码。
//
// 为什么先 prepare 再 enable：prepare 会清掉可能挂起的旧中断并写优先级；
// QEMU 6.2 的 Timer0 CTRL 中 IRQEN 是 bit3（与 CMSDK TRM 的 bit1 不同，以 QEMU
// 行为为准）；设备中断优先级 0x80 必须低于 PendSV 0xE0，否则异常返回时的换栈
// 会被嵌套抢占污染（S5.3b1 R1 的教训）。
//
// 期望：串口输出 "QLANG-IRQ-OK\n"，退出码 42，中断计数恰好 1；
// 中断没来（超时）返回 9，计数不等于 1 返回 8——负向分支也有可观测退出码。
extern "c" {
    fn qlrt_mmio_write32(address: Int, value: U32) -> Void
    fn ql_bare_timer0_prepare(reload_ticks: U32, irq_priority: U32) -> Void
    fn ql_bare_timer0_enable_irq() -> Void
    fn ql_bare_timer0_start() -> Void
    fn ql_bare_timer0_stop() -> Void
    fn ql_bare_timer0_interrupt_count() -> U32
}

// 0x40004000 DATA / 0x40004008 CTRL
fn put_byte(byte: U32) -> Void {
    qlrt_mmio_write32(0x40004000, byte)
}

fn main() -> Int {
    // UART0 CTRL 的 TX_EN 是 bit0，不置位时 DATA 写入会被丢弃。
    qlrt_mmio_write32(0x40004008, 1 as U32)

    // 25000 ticks = 1 ms @ 25 MHz（mps2-an385 SYSCLK）；优先级 0x80。
    ql_bare_timer0_prepare(25000 as U32, 0x80 as U32)
    ql_bare_timer0_enable_irq()
    ql_bare_timer0_start()

    // 轮询 ISR 计数而不是读 INTSTATUS：计数非 0 才证明 handler 真的执行过，
    // 只看到中断挂起位无法区分"中断被屏蔽"和"中断进过 CPU"。
    var count: U32 = ql_bare_timer0_interrupt_count()
    var spins: Int = 0
    while count == (0 as U32) {
        count = ql_bare_timer0_interrupt_count()
        spins = spins + 1
        if spins > 10000000 {
            return 9
        }
    }
    ql_bare_timer0_stop()

    // "QLANG-IRQ-OK\n"
    put_byte(0x51 as U32) // Q
    put_byte(0x4C as U32) // L
    put_byte(0x41 as U32) // A
    put_byte(0x4E as U32) // N
    put_byte(0x47 as U32) // G
    put_byte(0x2D as U32) // -
    put_byte(0x49 as U32) // I
    put_byte(0x52 as U32) // R
    put_byte(0x51 as U32) // Q
    put_byte(0x2D as U32) // -
    put_byte(0x4F as U32) // O
    put_byte(0x4B as U32) // K
    put_byte(0x0A as U32) // \n

    if count == (1 as U32) {
        return 42
    }
    return 8
}
