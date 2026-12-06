/*
 * 裸机向量表（Cortex-M3，16 项）。
 *
 * 复位时硬件从 flash 起始处读初始 MSP 和 Reset_Handler；S5.0 其它槽位只指向
 * Default_Handler。S5.2 的运行时（crates/ql-runtime/src/fiber/bare/switch.rs）
 * 提供强符号 SVC_Handler / PendSV_Handler：前者是显式切换（spawn/join/yield/
 * park 的 `svc 0`），后者是延迟切换（中断里 wake 之后挂起的 PendSV）。S5.3
 * 的平台切片必须把槽 11/14 指向它们，裸机上的 `go`/`scope`/`join` 才能真正换栈；
 * 仍指向 Default_Handler 时任何一次切换都会直接以退出码 1 停住。
 *
 * 这两个符号由 ql-runtime 静态库提供，因此裸机可执行文件的链接输入必须包含
 * `--platform thumbv7m` 对应的 ql-runtime 静态库（由驱动按目标自动补上）。
 * KEEP(*(.vectors)) 保证 --gc-sections 不把这张表当死数据丢掉。
 */

extern unsigned int _estack;
void Reset_Handler(void);
void Default_Handler(void);
extern void SVC_Handler(void);
extern void PendSV_Handler(void);

__attribute__((section(".vectors"), used))
void (*const ql_vector_table[16])(void) = {
    (void (*)(void))(&_estack), /* 初始 MSP */
    Reset_Handler,              /* 复位 */
    Default_Handler,            /* NMI */
    Default_Handler,            /* HardFault */
    Default_Handler,            /* MemManage */
    Default_Handler,            /* BusFault */
    Default_Handler,            /* UsageFault */
    0,
    0,
    0,
    0,
    SVC_Handler,     /* SVCall：S5.2 显式上下文切换 */
    Default_Handler, /* DebugMon */
    0,
    PendSV_Handler,  /* PendSV：S5.2 延迟上下文切换 */
    Default_Handler, /* SysTick */
};
