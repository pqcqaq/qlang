/*
 * S5.3b1：CMSDK APB Timer0 平台垫片（QEMU mps2-an385，0x40000000 / NVIC IRQ8）。
 *
 * 这个文件是"中断 → 唤醒 parked fiber"这条验收链路的平台侧一半：寄存器编程在
 * 这里，唤醒策略也在 ISR 里。放在平台层（而不是某个示例里）的原因：
 *   - 向量表槽 24 需要一个稳定的 Timer0_IRQHandler 符号（vectors.c 引用它），
 *     裸机可执行文件无论用不用定时器都得能链接；
 *   - ISR 里调用 qlrt_task_wake 会走运行时的"ISR 延迟抢占"路径
 *     （handler 模式只装 PendSV，异常返回时再由 PendSV 换栈），这是 R1 修复的
 *     那条路径，需要一个真实中断源反复可复现地压它。
 *
 * 没有把寄存器写死进示例的好处：示例只表达"谁在等、等到后怎么断言"，
 * 换板子/换 QEMU 机器时只需要改这个文件。
 *
 * 寄存器口径（QEMU 6.2 hw/timer/cmsdk-apb-timer.c，与 CMSDK TRM 一致）：
 *   CTRL 0x00：EN=bit0、IRQEN=bit3；RELOAD 0x08；INTSTATUS 0x0C（bit0，W1C，
 *   没有 INTCLR 寄存器）；NVIC IRQ8：ISER0=0xE000E100 bit8、IPR8=0xE000E408。
 *
 * 优先级为什么必须在这里配：Cortex-M 里数值越小优先级越高。Timer0 用 0x80
 * （可被 PendSV 抢占的下限），PendSV 用 0xE0；如果 PendSV 优先级比设备 IRQ 高，
 * ISR 里挂起的 PendSV 会嵌套抢占 Timer0 ISR，用 handler 的 MSP 去换 fiber 栈，
 * 保存区立刻被污染（s53b 探针里实测 HardFault）。
 */
#include <stdint.h>

/* ql-runtime 的稳定 C-ABI（ABI v1.5，见 docs/design/concurrency.md）。 */
typedef struct QlTask QlTask;
extern void qlrt_task_wake(QlTask *task);

#define QL_REG(address) (*(volatile uint32_t *)(address))

#define TIMER0_CTRL QL_REG(0x40000000u)
#define TIMER0_RELOAD QL_REG(0x40000008u)
#define TIMER0_INTSTATUS QL_REG(0x4000000Cu)
#define NVIC_ISER0 QL_REG(0xE000E100u)
#define NVIC_ICER0 QL_REG(0xE000E180u)
#define NVIC_IPR8 QL_REG(0xE000E408u)
/* SHPR3 的 byte2 是 PendSV（0xE000ED22）；整字写时 SysTick（byte3）一并清零。 */
#define NVIC_SHPR3 QL_REG(0xE000ED20u)

#define TIMER0_CTRL_EN (1u << 0)
#define TIMER0_CTRL_IRQEN (1u << 3)

/* 1 ms @ 25 MHz（mps2-an385 的 SYSCLK）——QEMU 上远早于自旋上界，演示不会超时。 */
#define TIMER0_DEFAULT_RELOAD 25000u
/* 设备 IRQ 优先级；必须低于 PendSV（见文件头说明）。 */
#define TIMER0_IRQ_PRIORITY 0x80u
#define PENDSV_IRQ_PRIORITY 0xE0u

static volatile uint32_t timer0_interrupts;
static volatile uint32_t timer0_wakes;
static QlTask *timer0_wakee;

uint32_t ql_bare_timer0_interrupt_count(void) { return timer0_interrupts; }

uint32_t ql_bare_timer0_wake_count(void) { return timer0_wakes; }

/* 停表、清 W1C 中断、写 RELOAD 与优先级。不使能 NVIC、不启动——负控需要把
 * "中断到不了（不使能 NVIC）"和"到了但不唤醒（wakee=0）"分开构造。 */
void ql_bare_timer0_prepare(uint32_t reload_ticks, uint32_t irq_priority) {
    TIMER0_CTRL = 0u;
    TIMER0_INTSTATUS = 1u; /* W1C：清掉可能已挂起的旧中断 */
    TIMER0_RELOAD = reload_ticks;
    NVIC_IPR8 = irq_priority;
    NVIC_SHPR3 = ((uint32_t)PENDSV_IRQ_PRIORITY) << 16;
}

void ql_bare_timer0_set_wakee(QlTask *task) { timer0_wakee = task; }

void ql_bare_timer0_enable_irq(void) { NVIC_ISER0 = (1u << 8); }

void ql_bare_timer0_disable_irq(void) { NVIC_ICER0 = (1u << 8); }

void ql_bare_timer0_start(void) {
    TIMER0_CTRL = TIMER0_CTRL_EN | TIMER0_CTRL_IRQEN;
}

void ql_bare_timer0_stop(void) { TIMER0_CTRL = 0u; }

/* 便捷封装：典型"waiter 武装定时器后 park"只需要一次调用。 */
void ql_bare_timer0_arm(QlTask *task, uint32_t reload_ticks) {
    ql_bare_timer0_prepare(reload_ticks, TIMER0_IRQ_PRIORITY);
    ql_bare_timer0_set_wakee(task);
    ql_bare_timer0_enable_irq();
    ql_bare_timer0_start();
}

/* 向量表槽 24（IRQ8）。只做三件事：清中断、计数、唤醒预先登记的 waiter。
 * 单次中断后立刻停表：验收要断言"恰好一次 IRQ"，周期模式会让计数与抢占时机
 * 变得不可预测。停表/清标志都必须在 wake 之前完成，否则 PendSV 抢回 fiber 时
 * 中断可能再次挂起。 */
void Timer0_IRQHandler(void) {
    TIMER0_INTSTATUS = 1u;
    timer0_interrupts++;
    TIMER0_CTRL = 0u;

    if (timer0_wakee != 0) {
        timer0_wakes++;
        qlrt_task_wake(timer0_wakee);
    }
}
