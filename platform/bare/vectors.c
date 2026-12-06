/*
 * 裸机向量表（Cortex-M3，16 项）。
 *
 * 复位时硬件从 flash 起始处读初始 MSP 和 Reset_Handler；其余槽位在 S5.0 只
 * 指向 Default_Handler，S5.1 的 PendSV/SysTick 会替换对应项。KEEP(*(.vectors))
 * 保证 --gc-sections 不把这张表当死数据丢掉。
 */

extern unsigned int _estack;
void Reset_Handler(void);
void Default_Handler(void);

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
    Default_Handler, /* SVCall */
    Default_Handler, /* DebugMon */
    0,
    Default_Handler, /* PendSV */
    Default_Handler, /* SysTick */
};
