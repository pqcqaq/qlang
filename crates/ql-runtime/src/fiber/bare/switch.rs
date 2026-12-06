//! Cortex-M3 上下文切换：S5.1 只固化**栈帧布局**与陷阱出口，PendSV 在 S5.2 实现。
//!
//! # 已冻结的布局（S5.2 直接消费，不再改 ABI）
//!
//! Cortex-M 异常入口由硬件压帧 8 个字（R0-R3、R12、LR、PC、xPSR），PendSV
//! 再软件压 R4-R11 8 个字；因此每个新 fiber 的静态栈顶预留
//! [`STACK_HEAD_RESERVED`] 字节。S5.2 的 PendSV 保存区（`r4..r11`）正好落在
//! 硬件帧下方，恢复时先弹软件保存区、再 `bx LR`（`0xFFFF_FFFD` = 线程模式 PSP）
//! 让硬件弹帧进入 [`super::sched::qlrt_task_body`]。
//!
//! S5.1 没有 PendSV：任何需要真正切换的操作都走 [`trap_switch`]，打印诊断后
//! 停在原地（semihosting 可用时先退出）。这样做是为了让"尚未实现"在裸机上
//! 表现为**可读的确定性失败**，而不是错乱的就绪队列状态。

use core::fmt::Write as _;

use crate::foundation::message::{TRAP_LINE_BYTES, TrapLine};
use crate::foundation::sched::SwitchPlan;

use super::trap;

/// 硬件异常帧：R0-R3、R12、LR、PC、xPSR，共 8 字。
const HARDWARE_FRAME_WORDS: usize = 8;
/// 软件保存区：R4-R11，共 8 字。
const SOFTWARE_SAVE_WORDS: usize = 8;
/// 硬件异常帧字节数（32 字节）。
pub(crate) const HARDWARE_FRAME_BYTES: usize = HARDWARE_FRAME_WORDS * 4;
/// 软件保存区字节数（32 字节）。
pub(crate) const SOFTWARE_SAVE_BYTES: usize = SOFTWARE_SAVE_WORDS * 4;
/// 每个静态栈顶部为切换帧预留的字节数（软件保存区 + 硬件异常帧 = 64 字节）。
pub(crate) const STACK_HEAD_RESERVED: usize = SOFTWARE_SAVE_BYTES + HARDWARE_FRAME_BYTES;

/// Thumb 模式在 xPSR 里的标志位（T 位）；异常返回时 PC 的 bit0 必须为 1。
const XPSR_THUMB: u32 = 0x0100_0000;
/// EXC_RETURN：异常返回后使用线程模式 + PSP（新 fiber 的栈）。
const EXC_RETURN_THREAD_PSP: u32 = 0xFFFF_FFFD;

/// S5.1 尚未实现上下文切换时唯一的出口文案。
pub(crate) const SWITCH_UNAVAILABLE: &str = "bare-metal fiber context switching is not implemented in S5.1; the S5.2 PendSV backend completes the switch";

/// 把调度决策翻译成"当前后端能做什么"。
///
/// `Stay` 不需要切换（例如 park 前已经收到唤醒许可），可以正常返回；任何真实
/// 切换在 S5.1 都是未实现，直接 trap。
pub(crate) fn trap_switch(plan: SwitchPlan) -> ! {
    match plan {
        SwitchPlan::Stay => trap::trap_text(
            "internal bare scheduler error: context switch requested with Stay plan",
        ),
        SwitchPlan::ToRoot | SwitchPlan::ToTask(_) => trap::trap_text(SWITCH_UNAVAILABLE),
    }
}

/// `qlrt_scope_exit` 发现还有未完成的挂靠任务：S5.1 无法阻塞 join 它们。
pub(crate) fn trap_pending_scope(pending: usize) -> ! {
    let mut line = TrapLine::<TRAP_LINE_BYTES>::new();
    let _ = write!(
        line,
        "qlrt_scope_exit: {pending} task(s) still pending; bare-metal join requires \
         context switching (S5.2)"
    );
    trap::trap(line.as_str())
}

/// 在静态栈顶写入 Cortex-M 初始栈帧，返回新 fiber 的初始 SP。
///
/// 布局（低地址 → 高地址，`top` 16 字节对齐，`STACK_HEAD_RESERVED` 是 16 的倍数）：
///
/// ```text
/// [r4 r5 r6 r7 r8 r9 r10 r11][r0 r1 r2 r3 r12 lr pc xpsr]
///  <------ 软件保存区 ------><------ 硬件异常帧 ------>
/// ```
///
/// 不变量：
/// - `pc = entry | 1`（Thumb 位），`xpsr = 0x0100_0000`（T 位），否则 Cortex-M3
///   取指即 HardFault；
/// - `lr = EXC_RETURN_THREAD_PSP`，让 PendSV 异常返回回到线程模式并继续用 PSP；
/// - 所有寄存器初值为 0（R0/R1 是 thunk 的 env/out 参数，由 `qlrt_task_body`
///   自己按当前任务填充，不依赖栈帧传参）。
///
/// # Safety
///
/// `top` 必须指向一块可写、足够放下 [`STACK_HEAD_RESERVED`] 字节且 16 字节对齐的
/// 静态栈区顶部（`StackPool::end` 的返回值满足该条件）。
pub(crate) unsafe fn init_task_stack(top: *mut u8, entry: usize) -> *mut u8 {
    let frame = top.wrapping_sub(STACK_HEAD_RESERVED);
    let sp = frame as *mut u32;
    unsafe {
        // 软件保存区：R4-R11。
        for word in 0..SOFTWARE_SAVE_WORDS {
            sp.add(word).write_volatile(0);
        }
        let hardware = sp.add(SOFTWARE_SAVE_WORDS);
        // 硬件异常帧：R0-R3、R12、LR、PC、xPSR。
        hardware.add(0).write_volatile(0); // r0
        hardware.add(1).write_volatile(0); // r1
        hardware.add(2).write_volatile(0); // r2
        hardware.add(3).write_volatile(0); // r3
        hardware.add(4).write_volatile(0); // r12
        hardware.add(5).write_volatile(EXC_RETURN_THREAD_PSP); // lr
        hardware.add(6).write_volatile((entry | 1) as u32); // pc（Thumb 位）
        hardware.add(7).write_volatile(XPSR_THUMB); // xpsr
    }
    frame
}
