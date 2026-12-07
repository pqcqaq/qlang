/* S5.3b1 验收夹具：ISR 唤醒 parked fiber（裸机 / QEMU mps2-an385）。
 *
 * 结构（与 docs/design/concurrency.md §11.7 的唤醒约定一致）：
 *   W（waiter）先跑：登记自己为 Timer0 的唤醒目标 -> 武装 1ms 单次中断 -> park
 *   S（spinner）接管 CPU，持续写 spin_progress
 *   根 fiber join(S) 阻塞（join 内部 park）
 *   Timer0 IRQ 打断 S：平台 ISR 清标志、停表、qlrt_task_wake(W)
 *   异常返回时 PendSV 抢占 S：保存 S 的 PSP、恢复 W（W 从 park 点继续）
 *   S 跑完 -> 根 fiber 被 join 唤醒 -> 逐项断言
 *
 * 为什么这些断言能区分"修复前/后"：修复前 ISR 路径采样的是**当前任务 S 的
 * SP**（fiber 栈），而不是硬件压栈后的**线程 PSP**；`touched` 于是落在 S 的
 * 栈槽之外，运行时按下溢 trap，stderr 打出
 * "sampled stack pointer ... left its own stack slot"，但 trap 走 SYS_EXIT 0，
 * 退出码仍是 0。所以驱动必须**同时**看 stderr 与 serial，不能只看 exit code。
 *
 * NC 编译开关（矩阵负控）：
 *   -DNC=1：不使能 NVIC -> 中断永远到不了，W 永远 park，exit 2；
 *   -DNC=2：使能中断但 set_wakee(0) -> ISR 收到了却不 wake，exit 2。
 * 二者都证明"是 qlrt_task_wake 而不是 IRQ 本身唤醒了 W"。
 */
#include <stdint.h>

#ifndef NC
#define NC 0
#endif

/* ql-runtime 稳定 C-ABI（ABI v1.5）。 */
typedef struct QlTask QlTask;
extern QlTask *qlrt_task_spawn(void (*thunk)(uint8_t *, uint8_t *), const uint8_t *env,
                               uint64_t env_size, uint64_t out_size, uint64_t stack_size);
extern QlTask *qlrt_task_self(void);
extern void qlrt_task_yield(void);
extern void qlrt_task_park(void);
extern void qlrt_task_join(QlTask *task);
extern void qlrt_task_free(QlTask *task);
extern void __semihost_write_string(const char *s);

/* S5.3b1 平台垫片（platform/bare/timer0.c）。 */
extern void ql_bare_timer0_prepare(uint32_t reload_ticks, uint32_t irq_priority);
extern void ql_bare_timer0_set_wakee(QlTask *task);
extern void ql_bare_timer0_enable_irq(void);
extern void ql_bare_timer0_start(void);
extern uint32_t ql_bare_timer0_interrupt_count(void);
extern uint32_t ql_bare_timer0_wake_count(void);

#define SCB_ICSR (*(volatile uint32_t *)0xE000ED04u)

#define SPIN_LIMIT 20000000u
#define TIMER_RELOAD 25000u /* 25MHz SYSCLK -> 1ms */
#define TIMER_PRIORITY 0x80u

static volatile uint32_t waiter_armed;
static volatile uint32_t waiter_resumed;
static volatile uint32_t resumed_at_spin;
static volatile uint32_t resumed_while_spinning;
static volatile uint32_t spinner_done;
static volatile uint32_t spin_progress;
static QlTask *waiter_handle;

static void waiter_thunk(uint8_t *env, uint8_t *out) {
    (void)env;
    (void)out;
    waiter_handle = qlrt_task_self(); /* 记住自己的句柄，ISR 用它唤醒 */

    ql_bare_timer0_prepare(TIMER_RELOAD, TIMER_PRIORITY);
#if NC == 1
    /* 负控 1：登记了唤醒目标但不使能 NVIC，中断永远到不了 -> 这次 park 没人唤醒。 */
    ql_bare_timer0_set_wakee(waiter_handle);
    waiter_armed = 1u;
#elif NC == 2
    /* 负控 2：使能中断但故意不登记唤醒目标 -> ISR 收到中断也不 wake。 */
    ql_bare_timer0_set_wakee(0);
    ql_bare_timer0_enable_irq();
    waiter_armed = 1u;
#else
    ql_bare_timer0_set_wakee(waiter_handle);
    ql_bare_timer0_enable_irq();
    waiter_armed = 1u;
#endif
    /* 先把中断源武装好再 park：顺序反了（park 后才启动）会有"没人接力"的窗口。 */
    ql_bare_timer0_start();
    qlrt_task_park();

    /* 走到这里只能是被 qlrt_task_wake 唤醒。 */
    waiter_resumed = 1u;
    resumed_at_spin = spin_progress;
    resumed_while_spinning = (spinner_done == 0u) ? 1u : 0u;
}

static void spinner_thunk(uint8_t *env, uint8_t *out) {
    (void)env;
    (void)out;
    for (volatile uint32_t i = 0; i < SPIN_LIMIT; i++) {
        spin_progress = i;
        if (waiter_resumed != 0u) {
            break; /* W 已经接管过 CPU：收尾即可，避免固定 20M 次拖慢矩阵 */
        }
    }
    spinner_done = 1u;
}

int main(void) {
    QlTask *w = qlrt_task_spawn(waiter_thunk, 0, 0, 0, 0);
    if (w == 0) {
        __semihost_write_string("FAIL spawn waiter\n");
        return 1;
    }
    qlrt_task_yield(); /* 让 waiter 先武装并 park，再启动 spinner */

    QlTask *s = qlrt_task_spawn(spinner_thunk, 0, 0, 0, 0);
    if (s == 0) {
        __semihost_write_string("FAIL spawn spinner\n");
        return 1;
    }
    qlrt_task_join(s);
    qlrt_task_free(s);
#if NC == 0
    /* 负控里 waiter 仍停在 park 点：free 一个未完成的 fiber 会被运行时拒绝
     * （"free of unfinished fiber"），所以只在正例里回收。 */
    qlrt_task_free(w);
#endif

    const uint32_t irq = ql_bare_timer0_interrupt_count();
    const uint32_t wakes = ql_bare_timer0_wake_count();

#if NC == 1
    /* 期望：中断没到、没人唤醒。exit 2 是本负控的"预期失败码"。 */
    if (irq == 0u && wakes == 0u && waiter_armed == 1u && waiter_resumed == 0u) {
        __semihost_write_string("PROBE-NC-NO-IRQ PASS (exit 2)\n");
        return 2;
    }
    __semihost_write_string("PROBE-NC-NO-IRQ FAIL\n");
    return 1;
#elif NC == 2
    /* 期望：中断到了、ISR 执行了，但没有 wake -> W 没恢复。 */
    if (irq == 1u && wakes == 0u && waiter_armed == 1u && waiter_resumed == 0u) {
        __semihost_write_string("PROBE-NC-NO-WAKE PASS (exit 2)\n");
        return 2;
    }
    __semihost_write_string("PROBE-NC-NO-WAKE FAIL\n");
    return 1;
#else
    if (irq != 1u) {
        __semihost_write_string("FAIL irq-count\n");
        return 3;
    }
    if (wakes != 1u) {
        __semihost_write_string("FAIL wake-count\n");
        return 4;
    }
    if (waiter_resumed != 1u) {
        __semihost_write_string("FAIL no-resume\n");
        return 5;
    }
    if (resumed_while_spinning != 1u) {
        __semihost_write_string("FAIL resumed-after-spin\n");
        return 6;
    }
    /* 恢复发生在 spinner 中途：W 是"抢占"回来的，而不是等 S 跑完自然调度。 */
    if (resumed_at_spin == 0u) {
        __semihost_write_string("FAIL resumed-at-spin0\n");
        return 7;
    }
    if ((SCB_ICSR & (1u << 28)) != 0u) {
        __semihost_write_string("FAIL pendsv-still-set\n");
        return 8;
    }
    __semihost_write_string("PROBE-ISR-WAKE PASS\n");
    return 0;
#endif
}
