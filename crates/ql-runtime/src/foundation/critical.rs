//! 可重入临界区与 ISR 上下文判定（S5.2 / concurrency.md §9 B-03、B-04）。
//!
//! S5.1 的裸机后端只有一层不可嵌套的临界区：进入时读一次 PRIMASK 并关中断，
//! 退出时按 bit0 恢复。S5.2 引入 PendSV/SVC 与"中断里 `wake`"之后，同一个操作
//! 会嵌套经过多层临界区（切换路径里先做延迟回收、再装切换槽位；中断入口也要
//! 在自己的临界区里改就绪环），因此需要：
//!
//! - **嵌套计数**：只有最外层进入时记录 PRIMASK，只有最外层退出时才真正恢复
//!   中断状态；内层只加计数，绝不在内层开中断（否则会把外层临界区撕开）；
//! - **ISR 上下文判定**：读 IPSR（`xPSR` 的低 9 位）判断当前是否在异常处理里。
//!   B-04 规定 ISR 里 MUST NOT 启动/join/切换 fiber，只允许 `qlrt_task_wake`，
//!   所以 ABI 入口用这里的判定拒绝其余调用并给出可读诊断（见
//!   [`IsrContextError`]），而不是在异常栈上跑 fiber 代码。
//!
//! 本模块是纯逻辑（不碰硬件），因此宿主单测可以直接覆盖嵌套路径；真正的
//! `mrs PRIMASK` / `cpsid i` 指令在 `fiber::bare::sched` 里，由这里的状态机接线。

use core::fmt;

/// IPSR 在 `xPSR` 中占低 9 位：非 0 表示当前正处在某个异常/中断处理里。
pub(crate) const IPSR_EXCEPTION_MASK: u32 = 0x1FF;

/// 可重入临界区的嵌套状态；裸机后端把唯一实例放在 `static mut` 里。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct CriticalDepth {
    depth: u32,
    saved_primask: u32,
}

impl CriticalDepth {
    /// 空闲状态：不在任何临界区里。
    pub(crate) const fn new() -> Self {
        Self {
            depth: 0,
            saved_primask: 0,
        }
    }

    /// 当前嵌套层数（0 = 不在临界区）。
    pub(crate) const fn depth(&self) -> u32 {
        self.depth
    }

    /// 最外层进入时记录的 PRIMASK（bit0 = 进入前是否已关中断）。
    pub(crate) const fn saved_primask(&self) -> u32 {
        self.saved_primask
    }

    /// 进入一层临界区。
    ///
    /// 返回 `true` 表示这是**最外层**：调用方必须真正执行 `cpsid i`，并在退出时
    /// 用这里记录的 PRIMASK 恢复。嵌套层返回 `false`，调用方什么也不做（中断
    /// 已经关着，重复 `cpsid i` 无副作用，但恢复时千万不能开中断）。
    pub(crate) fn enter(&mut self, primask: u32) -> bool {
        self.depth = self.depth.saturating_add(1);
        if self.depth == 1 {
            self.saved_primask = primask & 1;
            true
        } else {
            false
        }
    }

    /// 退出一层临界区。
    ///
    /// 返回 `Some(primask)` 表示已退出**最外层**，调用方按该值恢复中断状态；
    /// 返回 `None` 表示还有外层临界区，中断必须保持关闭。
    ///
    /// 不变量：退出次数不得多于进入次数。释放构建下用 `debug_assert!` 暴露
    /// 调用方错误，并且仍然 fail-closed（不返回"可以开中断"的信号）。
    pub(crate) fn exit(&mut self) -> Option<u32> {
        debug_assert!(self.depth > 0, "临界区退出次数多于进入次数");
        if self.depth == 0 {
            return None;
        }
        self.depth -= 1;
        if self.depth == 0 {
            Some(self.saved_primask)
        } else {
            None
        }
    }
}

/// `xPSR`/IPSR 是否表示"当前在异常处理里"（含 SVC/PendSV/SysTick 等）。
pub(crate) const fn is_interrupt_context(ipsr: u32) -> bool {
    ipsr & IPSR_EXCEPTION_MASK != 0
}

/// ISR 里调用了只允许任务上下文使用的 ABI 入口。
///
/// 携带调用点名字（`"qlrt_task_spawn"` 等），trap 文案里能直接指出来源；
/// 文案同时说明"ISR 里唯一允许的运行时调用是 `qlrt_task_wake`"。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct IsrContextError {
    operation: &'static str,
}

impl IsrContextError {
    /// 为某个 ABI 入口名构造诊断。
    pub(crate) const fn new(operation: &'static str) -> Self {
        Self { operation }
    }

    /// 被拒绝的 ABI 入口名（供测试与文案复用）。
    pub(crate) const fn operation(&self) -> &'static str {
        self.operation
    }
}

impl fmt::Display for IsrContextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "bare-metal runtime: {} must run in task context, not inside an interrupt \
             service routine: an ISR may only wake a parked fiber with qlrt_task_wake; \
             starting, joining, freeing, or switching fibers from an ISR would run fiber \
             code on the exception stack",
            self.operation
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting_records_primask_only_at_outermost_enter() {
        let mut critical = CriticalDepth::new();
        assert_eq!(critical.depth(), 0);
        // 外层进入时 PRIMASK bit0 = 0（中断原本开着）。
        assert!(critical.enter(0));
        assert_eq!(critical.depth(), 1);
        assert_eq!(critical.saved_primask(), 0);
        // 内层进入不覆盖已记录的 PRIMASK，也不报告"最外层"。
        assert!(!critical.enter(1));
        assert_eq!(critical.depth(), 2);
        assert_eq!(critical.saved_primask(), 0);
        assert!(!critical.enter(0));
        assert_eq!(critical.depth(), 3);
    }

    #[test]
    fn exit_reports_restore_only_at_outermost_exit() {
        let mut critical = CriticalDepth::new();
        assert!(critical.enter(1));
        assert!(!critical.enter(0));
        assert_eq!(critical.exit(), None);
        assert_eq!(critical.depth(), 1);
        // 只有最后一层退出才告诉调用方"按记录的 PRIMASK 恢复"。
        assert_eq!(critical.exit(), Some(1));
        assert_eq!(critical.depth(), 0);
        // 归零后可以重新开始一轮，且记录值被新的一轮覆盖。
        assert!(critical.enter(0));
        assert!(!critical.enter(0));
        assert_eq!(critical.exit(), None);
        assert_eq!(critical.exit(), Some(0));
        // 额外的退出是调用方错误：由 `exit` 里的 `debug_assert!` 拦下（fail-closed）。
        assert_eq!(critical.depth(), 0);
    }

    #[test]
    fn interrupt_context_is_decided_by_ipsr_low_bits() {
        assert!(!is_interrupt_context(0));
        assert!(is_interrupt_context(2)); // NMI
        assert!(is_interrupt_context(3)); // HardFault
        assert!(is_interrupt_context(11)); // SVCall
        assert!(is_interrupt_context(14)); // PendSV
        assert!(is_interrupt_context(15)); // SysTick
        // 高位是 xPSR 的其它标志位，必须被掩掉：IPSR=0 就是线程模式。
        assert!(!is_interrupt_context(0x0100_0000));
        assert!(is_interrupt_context(0x0100_000F));
        // 掩码只保留 9 位，超出部分不参与判定。
        assert!(!is_interrupt_context(0x200));
    }

    #[test]
    fn isr_context_error_names_the_operation() {
        let error = IsrContextError::new("qlrt_task_spawn");
        assert_eq!(error.operation(), "qlrt_task_spawn");
        let line = format!("{error}");
        assert!(line.contains("qlrt_task_spawn"), "{line}");
        assert!(line.contains("qlrt_task_wake"), "{line}");
        assert!(line.contains("interrupt service routine"), "{line}");
    }
}
