//! Cortex-M3 初始栈帧布局（S5.2 / concurrency.md §9 B-03）。
//!
//! 任务第一次被调度时不能"从函数开头进入"——Cortex-M 的异常返回会从栈上弹出
//! 一个硬件异常帧，于是新任务的初始栈必须已经被布置成"刚从异常返回"的样子。
//! 本模块固定这套布局，`fiber::bare::switch` 的 PendSV/SVC 与 `init_task_stack`
//! 直接消费它；布局是纯数据，所以宿主单测可以逐字段验证（[`init_task_stack`]
//! 只写内存、不发指令）。
//!
//! # 保存区（从低地址到高地址）
//!
//! | 相对保存区基址 | 内容 | 写入者 |
//! | --- | --- | --- |
//! | 0..32 | r4–r11（AAPCS 非易失寄存器） | 切换汇编 |
//! | 32..36 | PRIMASK（切换前的值，恢复时 `msr PRIMASK`） | 切换汇编 |
//! | 36..40 | 对齐填充（保持保存区 8 字节对齐） | — |
//! | 40..72 | 硬件异常帧 r0–r3, r12, lr, pc, xPSR | 异常进入 / 本模块初始化 |
//!
//! 保存区基址 8 字节对齐（栈顶 16 对齐，减 72 仍然是 8 的倍数），异常帧起始
//! （基址 + 40）同样 8 字节对齐，满足 AAPCS/异常返回对栈对齐的要求。
//!
//! # 为什么单独存 PRIMASK
//!
//! 显式切换用 `svc` 进入切换代码，而 `svc` 之前的临界区不能留到目标上下文里
//! （否则目标 fiber 一开始就关着中断）。把切换前的 PRIMASK 跟着上下文保存、
//! 在异常返回前恢复，目标上下文就回到"它被切走时"的中断状态；新任务的初始
//! PRIMASK 写 0（中断打开）。这是 concurrency.md §9 B-03 "保存 r4–r11 + LR +
//! xPSR" 的落地形式：xPSR 在硬件帧里（布局不变），PRIMASK 在软件区。

/// 硬件异常帧的字数：r0, r1, r2, r3, r12, lr, pc, xPSR。
pub(crate) const HARDWARE_FRAME_WORDS: usize = 8;
/// 硬件异常帧的字节数。
pub(crate) const HARDWARE_FRAME_BYTES: usize = HARDWARE_FRAME_WORDS * 4;
/// 软件保存区里 r4–r11 的字数。
pub(crate) const SOFTWARE_SAVE_WORDS: usize = 8;
/// 软件保存区里 r4–r11 的字节数。
pub(crate) const SOFTWARE_SAVE_BYTES: usize = SOFTWARE_SAVE_WORDS * 4;
/// PRIMASK 在保存区内的偏移。
pub(crate) const SOFTWARE_PRIMASK_OFFSET: usize = SOFTWARE_SAVE_BYTES;
/// 保存区总字节数：r4–r11 + PRIMASK + 4 字节对齐填充。
pub(crate) const SOFTWARE_SAVE_AREA_BYTES: usize = SOFTWARE_SAVE_BYTES + 8;
/// 新任务栈顶需要预留的字节数（保存区 + 硬件帧）。
pub(crate) const STACK_HEAD_RESERVED: usize = SOFTWARE_SAVE_AREA_BYTES + HARDWARE_FRAME_BYTES;
/// 异常帧内 `lr` 的偏移（保存区基址 + [`STACK_HEAD_RESERVED`] + 该值）。
pub(crate) const HARDWARE_LR_OFFSET: usize = 5 * 4;
/// 异常帧内 `pc` 的偏移。
pub(crate) const HARDWARE_PC_OFFSET: usize = 6 * 4;
/// 异常帧内 `xPSR` 的偏移。
pub(crate) const HARDWARE_XPSR_OFFSET: usize = 7 * 4;
/// 异常返回用的 EXC_RETURN：返回线程模式、使用 PSP。
pub(crate) const EXC_RETURN_THREAD_PSP: u32 = 0xFFFF_FFFD;
/// 异常返回用的 EXC_RETURN：返回线程模式、使用 MSP（根上下文）。
pub(crate) const EXC_RETURN_THREAD_MSP: u32 = 0xFFFF_FFF9;
/// Thumb 状态位：`pc` 的 bit0 必须为 1，否则异常返回立刻 UsageFault。
pub(crate) const XPSR_THUMB: u32 = 0x0100_0000;
/// Cortex-M 栈对齐粒度（异常返回会检查 SP 的 bit2）。
pub(crate) const STACK_ALIGNMENT: usize = 8;

/// 异常进入时硬件压栈后的 `PSP` 还原成被打断线程的真实 `SP`。
///
/// 硬件异常入口把 [`HARDWARE_FRAME_BYTES`] 字节的异常帧压到进程栈（`PSP`）之下，
/// 于是 ISR 里 `mrs psp` 读到的已经是压栈后的值；**加回帧长**才是被打断线程在
/// 被打断那一刻的栈顶。栈水位采样必须用这个还原值，否则会把"压栈前的 32 字节"
/// 也算成 fiber 已经用掉（或者更糟：直接用 handler 模式的 MSP，见 R1）。
#[inline]
pub(crate) fn interrupted_thread_sp(psp: usize) -> usize {
    psp.saturating_add(HARDWARE_FRAME_BYTES)
}

/// 切换前采样"即将离开的上下文"的栈指针：任务上下文用自己的 `SP`，异常上下文
/// 用被打断线程的 `PSP`（[`interrupted_thread_sp`]）。
///
/// # R1（S5.3b1）
///
/// `prepare_outgoing` 有两个调用点：任务上下文的 `perform_switch` 和 ISR 里的
/// `install_deferred_preemption`。后者运行在 handler 模式，此时 `sp` 是异常栈
/// （MSP），与被打断 fiber 的栈无关；如果照搬任务上下文的采样方式，栈水位会
/// 落在 fiber 栈槽之外，直接误报 `bare-metal stack overflow`（实测
/// `sampled stack pointer 0x20003c7c left its own stack slot`），而 ISR 唤醒
/// 场景恰恰要求走到这里。所以采样源必须按上下文选择。
#[inline]
pub(crate) fn outgoing_sp_sample(
    task_sp: usize,
    interrupted_psp: usize,
    in_exception: bool,
) -> usize {
    if in_exception {
        interrupted_thread_sp(interrupted_psp)
    } else {
        task_sp
    }
}

/// 在任务栈顶写一个"尚未运行过"的初始帧，返回保存区基址（即该任务的初始 SP）。
///
/// `top` 是该栈槽的最高地址（16 字节对齐），`entry` 是 fiber 入口函数的地址
/// （`qlrt_task_body`）。写入内容：
///
/// - 软件区 r4–r11 全 0（新任务没有要恢复的寄存器），PRIMASK = 0（中断打开）；
/// - 硬件帧 r0–r3/r12 全 0，`lr` = [`EXC_RETURN_THREAD_PSP`]，`pc` = `entry | 1`
///   （Thumb 位），`xPSR` = [`XPSR_THUMB`]。
///
/// # Safety
///
/// `top` 必须指向至少 [`STACK_HEAD_RESERVED`] 字节可写内存，且按 16 字节对齐。
pub(crate) unsafe fn init_task_stack(top: *mut u8, entry: usize) -> *mut u8 {
    let save_base = top.wrapping_sub(STACK_HEAD_RESERVED);
    // SAFETY: 调用方保证 `top` 之下 [`STACK_HEAD_RESERVED`] 字节可写；软件保存区
    // 与硬件帧都落在这一段里。
    unsafe {
        // 软件保存区：r4–r11 清零 + PRIMASK 0 + 对齐填充。用 write_bytes 一次性写，
        // 避免逐字节 volatile。
        core::ptr::write_bytes(save_base, 0, SOFTWARE_SAVE_AREA_BYTES);
        let hardware = save_base.add(SOFTWARE_SAVE_AREA_BYTES);
        // 硬件帧 r0–r3/r12/lr/pc/xPSR 逐个写。前 5 个字（r0–r3, r12）清零。
        for offset in [0usize, 4, 8, 12, 16] {
            write_word(hardware.add(offset), 0);
        }
        write_word(hardware.add(HARDWARE_LR_OFFSET), EXC_RETURN_THREAD_PSP);
        // Thumb 位：Cortex-M 只执行 Thumb，入口地址 bit0 必须置 1。
        write_word(hardware.add(HARDWARE_PC_OFFSET), (entry | 1) as u32);
        write_word(hardware.add(HARDWARE_XPSR_OFFSET), XPSR_THUMB);
    }
    save_base
}

/// 写一个 32 位字（裸机里栈内存可能被中断/调试器观察，统一用 volatile）。
#[inline]
unsafe fn write_word(address: *mut u8, value: u32) {
    unsafe { core::ptr::write_volatile(address as *mut u32, value) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 字节对齐的测试缓冲，模拟一个栈槽的尾部。
    #[repr(align(16))]
    struct TestTop([u8; 256]);

    #[test]
    fn layout_constants_are_consistent() {
        assert_eq!(HARDWARE_FRAME_BYTES, 32);
        assert_eq!(SOFTWARE_SAVE_BYTES, 32);
        // 保存区 = r4–r11 + PRIMASK + 4 字节对齐填充。
        assert_eq!(SOFTWARE_SAVE_AREA_BYTES, 40);
        assert_eq!(STACK_HEAD_RESERVED, 72);
        // 预留大小是 8 的倍数：异常返回对 SP 对齐有要求。
        assert_eq!(STACK_HEAD_RESERVED % STACK_ALIGNMENT, 0);
        assert_eq!(SOFTWARE_SAVE_AREA_BYTES % STACK_ALIGNMENT, 0);
        // 异常帧各字段偏移落在帧内（常量断言，编译期即可判定）。
        const _: () = assert!(HARDWARE_XPSR_OFFSET + 4 <= HARDWARE_FRAME_BYTES);
    }

    #[test]
    fn outgoing_sample_picks_the_interrupted_thread_stack_in_isr() {
        // 任务上下文：采样点就是当前 SP，不做修正。
        assert_eq!(
            outgoing_sp_sample(0x2000_3a00, 0xdead_beef, false),
            0x2000_3a00
        );
        // 异常上下文：用 PSP 还原被打断线程的 SP（加回 32 字节硬件帧），
        // 绝不能返回 handler 模式的 MSP（R1 的假栈溢出就是 MSP 混进来了）。
        assert_eq!(
            outgoing_sp_sample(0x2000_3c7c, 0x2000_3900, true),
            0x2000_3920
        );
        assert_eq!(
            interrupted_thread_sp(0x2000_3900),
            0x2000_3900 + HARDWARE_FRAME_BYTES
        );
        // 极端值只饱和、不回绕。
        assert_eq!(interrupted_thread_sp(usize::MAX), usize::MAX);
    }

    #[test]
    fn initial_frame_sets_hardware_exception_return() {
        let mut buffer = TestTop([0; 256]);
        // `top` 是栈槽的最高地址（一过末尾），初始帧写在它下方。
        // SAFETY: 缓冲区 256 字节、16 对齐，初始帧只需其下方 72 字节。
        let top = unsafe { buffer.0.as_mut_ptr().add(256) };
        let save_base = unsafe { init_task_stack(top, 0x0800_1235) };

        // 保存区基址 = 栈顶 - 72，且 8 字节对齐。
        assert_eq!(save_base as usize + STACK_HEAD_RESERVED, top as usize);
        assert_eq!((save_base as usize) % STACK_ALIGNMENT, 0);

        let word = |offset: usize| unsafe {
            core::ptr::read_volatile(save_base.add(offset) as *const u32)
        };
        // 软件保存区：r4–r11 与 PRIMASK 都是 0。
        for offset in (0..SOFTWARE_SAVE_BYTES).step_by(4) {
            assert_eq!(word(offset), 0, "r4-r11 slot at {offset} must start zeroed");
        }
        assert_eq!(
            word(SOFTWARE_PRIMASK_OFFSET),
            0,
            "new fibers run with IRQs on"
        );

        let hardware = SOFTWARE_SAVE_AREA_BYTES;
        // 硬件帧 r0–r3/r12 清零。
        for offset in [0usize, 4, 8, 12, 16] {
            assert_eq!(word(hardware + offset), 0);
        }
        // lr = EXC_RETURN_THREAD_PSP，pc = entry | 1，xPSR = Thumb 位。
        assert_eq!(word(hardware + HARDWARE_LR_OFFSET), EXC_RETURN_THREAD_PSP);
        assert_eq!(word(hardware + HARDWARE_PC_OFFSET), 0x0800_1235 | 1);
        assert_eq!(word(hardware + HARDWARE_XPSR_OFFSET), XPSR_THUMB);
    }

    #[test]
    fn entry_keeps_thumb_bit_and_survives_alignment() {
        let mut buffer = TestTop([0; 256]);
        // SAFETY: `top` 是一过末尾的最高地址，初始帧落在缓冲区内。
        let top = unsafe { buffer.0.as_mut_ptr().add(256) };
        // SAFETY: `top` 指向缓冲区内、其下方 72 字节可写，`init_task_stack` 只写这一段。
        // 偶数地址（非 Thumb 标记）也要被置上 bit0。
        let save_base = unsafe { init_task_stack(top, 0x2000_0000) };
        let pc = unsafe {
            core::ptr::read_volatile(
                save_base.add(SOFTWARE_SAVE_AREA_BYTES + HARDWARE_PC_OFFSET) as *const u32
            )
        };
        assert_eq!(pc & 1, 1, "Cortex-M entry must have the Thumb bit set");
        // 保存区基址 8 字节对齐，异常帧起始（+40）也 8 字节对齐。
        assert_eq!((save_base as usize) % STACK_ALIGNMENT, 0);
        assert_eq!(
            (save_base as usize + SOFTWARE_SAVE_AREA_BYTES) % STACK_ALIGNMENT,
            0
        );
    }
}
