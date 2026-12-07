/*
 * 裸机向量表（Cortex-M3，48 项）。
 *
 * 复位时硬件从 flash 起始处读初始 MSP 和 Reset_Handler；S5.0 其它槽位只指向
 * Default_Handler。S5.2 的运行时（crates/ql-runtime/src/fiber/bare/switch.rs）
 * 提供强符号 SVC_Handler / PendSV_Handler：前者是显式切换（spawn/join/yield/
 * park 的 `svc 0`），后者是延迟切换（中断里 wake 之后挂起的 PendSV）。S5.3
 * 的平台切片必须把槽 11/14 指向它们，裸机上的 `go`/`scope`/`join` 才能真正换栈；
 * 仍指向 Default_Handler 时任何一次切换都会直接以退出码 1 停住。
 *
 * S5.3b1 把表从 16 项扩到 48 项（16 个系统槽 + 32 个外部中断槽），槽 24
 * （0x60 = IRQ8）接 CMSDK APB Timer0，供 ISR 唤醒 fiber 的验收场景使用。
 * 表长必须覆盖到实际使能的中断号：NVIC 对表外的向量仍会取表尾之外的数据当
 * 入口地址，表现为随机跳转/HardFault，而不是"中断被忽略"。
 *
 * SVC_Handler / PendSV_Handler 由 ql-runtime 静态库提供，因此裸机可执行文件的
 * 链接输入必须包含 `--platform thumbv7m` 对应的 ql-runtime 静态库（由驱动按目标
 * 自动补上）。KEEP(*(.vectors)) 保证 --gc-sections 不把这张表当死数据丢掉。
 *
 * S5.3b：槽 3（HardFault）与槽 4（MemManage）也改指向 ql-runtime 的强符号
 * HardFault_Handler / MemManage_Handler：前者保持退出码 1 并补 HFSR/CFSR 诊断，
 * 后者在 MPU 守卫带命中时打印精确故障地址并以固定退出码 3 结束（见
 * crates/ql-runtime/src/fiber/bare/fault.rs 与 docs/design/concurrency.md §11.11）。
 */

extern unsigned int _estack;
void Reset_Handler(void);
void Default_Handler(void);
extern void SVC_Handler(void);
extern void PendSV_Handler(void);
extern void HardFault_Handler(void);
extern void MemManage_Handler(void);
void Timer0_IRQHandler(void);

__attribute__((section(".vectors"), used))
void (*const ql_vector_table[48])(void) = {
    (void (*)(void))(&_estack), /* 0x00 初始 MSP */
    Reset_Handler,              /* 0x04 复位 */
    Default_Handler,            /* 0x08 NMI */
    HardFault_Handler,          /* 0x0C HardFault：S5.3b 运行时诊断 + 退出码 1 */
    MemManage_Handler,          /* 0x10 MemManage：S5.3b MPU 守卫带命中 + 退出码 3 */
    Default_Handler,            /* 0x14 BusFault */
    Default_Handler,            /* 0x18 UsageFault */
    0, 0, 0, 0,                 /* 0x1C..0x28 保留 */
    SVC_Handler,                /* 0x2C SVCall：S5.2 显式上下文切换 */
    Default_Handler,            /* 0x30 DebugMon */
    0,                          /* 0x34 保留 */
    PendSV_Handler,             /* 0x38 PendSV：S5.2 延迟上下文切换 */
    Default_Handler,            /* 0x3C SysTick */
    Default_Handler,            /* 0x40 IRQ0 UART0 RX */
    Default_Handler,            /* 0x44 IRQ1 UART0 TX */
    Default_Handler,            /* 0x48 IRQ2 UART1 RX */
    Default_Handler,            /* 0x4C IRQ3 UART1 TX */
    Default_Handler,            /* 0x50 IRQ4 UART2 RX */
    Default_Handler,            /* 0x54 IRQ5 UART2 TX */
    Default_Handler,            /* 0x58 IRQ6 */
    Default_Handler,            /* 0x5C IRQ7 */
    Timer0_IRQHandler,          /* 0x60 IRQ8 CMSDK Timer0（0x40000000） */
    Default_Handler,            /* 0x64 IRQ9 CMSDK Timer1（0x40001000） */
    Default_Handler,            /* 0x68 IRQ10 dual timer（0x40002000） */
    Default_Handler,            /* 0x6C IRQ11 */
    Default_Handler,            /* 0x70 IRQ12 UART overflow OR */
    Default_Handler,            /* 0x74 IRQ13 */
    Default_Handler,            /* 0x78 IRQ14 */
    Default_Handler,            /* 0x7C IRQ15 */
    Default_Handler,            /* 0x80 IRQ16 */
    Default_Handler,            /* 0x84 IRQ17 */
    Default_Handler,            /* 0x88 IRQ18 UART3 RX */
    Default_Handler,            /* 0x8C IRQ19 UART3 TX */
    Default_Handler,            /* 0x90 IRQ20 UART4 RX */
    Default_Handler,            /* 0x94 IRQ21 UART4 TX */
    Default_Handler,            /* 0x98 IRQ22 */
    Default_Handler,            /* 0x9C IRQ23 */
    Default_Handler,            /* 0xA0 IRQ24 */
    Default_Handler,            /* 0xA4 IRQ25 */
    Default_Handler,            /* 0xA8 IRQ26 */
    Default_Handler,            /* 0xAC IRQ27 */
    Default_Handler,            /* 0xB0 IRQ28 */
    Default_Handler,            /* 0xB4 IRQ29 */
    Default_Handler,            /* 0xB8 IRQ30 */
    Default_Handler,            /* 0xBC IRQ31 */
};
