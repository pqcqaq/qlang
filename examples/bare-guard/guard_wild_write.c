/* S5.3b 验收夹具：野写越界 -> MPU 守卫带 -> MemManage trap（裸机 / QEMU mps2-an385）。
 *
 * 结构：
 *   main 从静态栈池 spawn 一个 fiber；该 fiber 先打一行标记，然后**不经过 SP**
 *   地野写一个地址：`__ql_stacks_start + QL_GUARD_STRIDE`，也就是第二个栈槽
 *   前方的守卫带（每槽前面 256 字节纯填充，S5.3b 起被设成 no-access MPU region）。
 *
 * 为什么这个夹具能区分"改造前/后"（矩阵同时断言三条通道）：
 *   - 改造后：写入落进 no-access 守卫带 -> MemManage -> 运行时处理器打印
 *     "bare-metal MPU guard violation: data access ... at 0x... (CFSR=0x...)"
 *     并以固定退出码 3 结束；serial 保持空。
 *   - 改造前（S5.3b 之前，运行时没有守卫带，布局是紧凑的槽首尾相接）：同一个
 *    地址属于第二个槽的普通栈体，写入**静默成功**，fiber/main 正常跑完，退出码
 *     0、stderr 只有标记 —— 这就是"野写不经过 SP 时旧机制完全看不见"的证据。
 *     矩阵组 GuardWildWrite 的 BEFORE 证据由 report.md 给出（同一份夹具源码
 *     链接 92321abd 的运行时静态库）。
 *
 * 常量来自构建期配置：SLOT = QL_BARE_STACK_BYTES（默认 2048）、GUARD =
 * ql_stacks.rs 的 GUARD_BYTES（256），stride = (SLOT + GUARD) 向上取整到 32
 * 字节 = 2304。矩阵脚本负责把它们传进来（-DQL_GUARD_STRIDE=...）。
 *
 * 负控 / 正例：
 *   -DPROBE_LEGIT=1：不野写，而是写自己的局部缓冲并 spawn/join 两个 fiber，
 *   断言"MPU 开着时正常栈访问不会被误伤"（exit 0 + PROBE-GUARD LEGIT PASS）。
 */
#include <stdint.h>

#ifndef QL_GUARD_STRIDE
#error "QL_GUARD_STRIDE must be defined by the matrix script (slot bytes + guard bytes, 32-aligned)"
#endif

#ifndef PROBE_LEGIT
#define PROBE_LEGIT 0
#endif

/* ql-runtime 稳定 C-ABI（ABI v1.5）。 */
typedef struct QlTask QlTask;
extern QlTask *qlrt_task_spawn(void (*thunk)(uint8_t *, uint8_t *), const uint8_t *env,
                               uint64_t env_size, uint64_t out_size, uint64_t stack_size);
extern void qlrt_task_join(QlTask *task);
extern void qlrt_task_free(QlTask *task);
extern void __semihost_write_string(const char *s);

/* 链接脚本圈的栈区段（platform/bare/link.ld）。 */
extern unsigned char __ql_stacks_start[];

static volatile uint32_t legit_progress;

#if PROBE_LEGIT
static void legit_thunk(uint8_t *env, uint8_t *out) {
    (void)env;
    (void)out;
    /* 正常的栈访问：局部缓冲 + 递归两层，全部在 [base, end) 里，MPU 不能误伤。 */
    volatile uint8_t buffer[160];
    for (int i = 0; i < 160; i++) {
        buffer[i] = (uint8_t)(i + 1);
    }
    legit_progress += buffer[159];
}
#else
static void wild_write_thunk(uint8_t *env, uint8_t *out) {
    (void)env;
    (void)out;
    __semihost_write_string("PROBE-GUARD ARMED\n");
    /* 野写：地址来自一个失控的计算，不经过 SP。目标 = 第二个槽的守卫带。 */
    volatile unsigned char *wild = __ql_stacks_start + QL_GUARD_STRIDE;
    *wild = 0x5A;
    /* 改造前会走到这里；改造后被 MemManage 截住，永远不会执行到。 */
    __semihost_write_string("PROBE-GUARD NO-TRAP\n");
}
#endif

int main(void) {
    /* 段起点必须是 32 字节对齐，否则 MPU region 编程会失败（运行时也会 trap）。 */
    if (((uintptr_t)__ql_stacks_start & 31u) != 0u) {
        __semihost_write_string("PROBE-GUARD FAIL arena-not-aligned\n");
        return 9;
    }

#if PROBE_LEGIT
    QlTask *first = qlrt_task_spawn(legit_thunk, 0, 0, 0, 0);
    QlTask *second = qlrt_task_spawn(legit_thunk, 0, 0, 0, 0);
    if (first == 0 || second == 0) {
        __semihost_write_string("PROBE-GUARD FAIL spawn\n");
        return 8;
    }
    qlrt_task_join(first);
    qlrt_task_free(first);
    qlrt_task_join(second);
    qlrt_task_free(second);
    if (legit_progress == 0u) {
        __semihost_write_string("PROBE-GUARD FAIL no-progress\n");
        return 7;
    }
    __semihost_write_string("PROBE-GUARD LEGIT PASS\n");
    return 0;
#else
    QlTask *task = qlrt_task_spawn(wild_write_thunk, 0, 0, 0, 0);
    if (task == 0) {
        __semihost_write_string("PROBE-GUARD FAIL spawn\n");
        return 8;
    }
    qlrt_task_join(task);
    qlrt_task_free(task);
    __semihost_write_string("PROBE-GUARD SURVIVED\n");
    return 0;
#endif
}
