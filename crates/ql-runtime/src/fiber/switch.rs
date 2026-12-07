//! 上下文切换底座：x86_64 Windows ABI 的寄存器保存/恢复与新任务的启动 trampoline。
//!
//! 保存区共 232 字节，其后紧跟 8 字节返回地址槽，因此新任务栈顶需要预留 240 字节：
//!
//! | 偏移 | 内容 |
//! | --- | --- |
//! | 0..160 | XMM6–XMM15 |
//! | 160..224 | rbx, rbp, rdi, rsi, r12, r13, r14, r15 |
//! | 224..232 | MXCSR（低 4 字节有效） |
//! | 232..240 | 返回地址（新任务里被伪造成 bootstrap） |
//!
//! Windows x64 ABI 要求 `call` 之后 `rsp % 16 == 8`；`sub rsp, 232` 后保存区基址
//! 正好 16 字节对齐，满足 `movaps` 的要求。恢复上下文时先还原寄存器，再
//! `add rsp, 232` / `ret`，于是每个上下文的栈在切换前后逐字节一致。
//!
//! 注意：这里还额外保存了 rdi / rsi。规格要求的集合是 rbx/rbp/r12–r15，
//! 但 Windows x64 ABI 同样把 rdi/rsi 视为非易失寄存器，漏存会让调用方
//! 在切换点之后读到被破坏的值；保存整个非易失集合是更安全的超集。

/// 保存区大小（字节）。
pub(crate) const SAVE_AREA_SIZE: usize = 232;
/// 新任务栈顶需要预留的字节数：保存区 + 返回地址槽。
pub(crate) const STACK_HEAD_RESERVED: usize = SAVE_AREA_SIZE + 8;
/// rbx 在保存区中的偏移；新任务启动时这里放任务指针。
pub(crate) const RBX_SLOT_OFFSET: usize = 160;
/// MXCSR 在保存区中的偏移。
pub(crate) const MXCSR_SLOT_OFFSET: usize = 224;
/// 新任务进入时 MXCSR 的默认值（屏蔽所有浮点异常，向零舍入等标准设置）。
pub(crate) const DEFAULT_MXCSR: u32 = 0x1F80;

#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
mod platform {
    use core::arch::global_asm;

    unsafe extern "C" {
        /// 保存当前上下文到 `*from_sp`，然后从 `to_sp` 恢复另一个上下文。
        #[link_name = "qlrt_task_switch"]
        pub(crate) fn qlrt_task_switch(from_sp: *mut *mut u8, to_sp: *mut u8);

        /// 新任务的第一条指令；进入时 rbx = 任务指针，rsp = 伪造保存区之后的栈顶。
        #[link_name = "qlrt_task_bootstrap"]
        pub(crate) fn qlrt_task_bootstrap();
    }

    // SAFETY: 这里是 S0 唯一一段手写机器码，约定如下：
    // - 入参 rcx = from_sp, rdx = to_sp（Windows x64 的前两个整数参数）；
    // - 保存区布局由上方常量固定，恢复顺序与保存顺序严格相反；
    // - `ret` 依赖调用方 `call` 压入的返回地址（新任务里是伪造的 bootstrap 地址）；
    // - bootstrap 在栈顶再次对齐并留出 32 字节 shadow space 后调用
    //   `qlrt_task_body(task)`，该函数永不返回。
    global_asm!(
        r#"
        .text
        .globl qlrt_task_switch
        .p2align 4
    qlrt_task_switch:
        sub rsp, 232
        movaps [rsp + 0],   xmm6
        movaps [rsp + 16],  xmm7
        movaps [rsp + 32],  xmm8
        movaps [rsp + 48],  xmm9
        movaps [rsp + 64],  xmm10
        movaps [rsp + 80],  xmm11
        movaps [rsp + 96],  xmm12
        movaps [rsp + 112], xmm13
        movaps [rsp + 128], xmm14
        movaps [rsp + 144], xmm15
        mov [rsp + 160], rbx
        mov [rsp + 168], rbp
        mov [rsp + 176], rdi
        mov [rsp + 184], rsi
        mov [rsp + 192], r12
        mov [rsp + 200], r13
        mov [rsp + 208], r14
        mov [rsp + 216], r15
        stmxcsr [rsp + 224]
        mov [rcx], rsp
        mov rsp, rdx
        movaps xmm6,  [rsp + 0]
        movaps xmm7,  [rsp + 16]
        movaps xmm8,  [rsp + 32]
        movaps xmm9,  [rsp + 48]
        movaps xmm10, [rsp + 64]
        movaps xmm11, [rsp + 80]
        movaps xmm12, [rsp + 96]
        movaps xmm13, [rsp + 112]
        movaps xmm14, [rsp + 128]
        movaps xmm15, [rsp + 144]
        mov rbx, [rsp + 160]
        mov rbp, [rsp + 168]
        mov rdi, [rsp + 176]
        mov rsi, [rsp + 184]
        mov r12, [rsp + 192]
        mov r13, [rsp + 200]
        mov r14, [rsp + 208]
        mov r15, [rsp + 216]
        ldmxcsr [rsp + 224]
        add rsp, 232
        ret

        .globl qlrt_task_bootstrap
        .p2align 4
    qlrt_task_bootstrap:
        and rsp, -16
        sub rsp, 32
        mov rcx, rbx
        call qlrt_task_body
        ud2
    "#
    );
}

#[cfg(not(all(target_arch = "x86_64", target_os = "windows")))]
mod platform {
    /// 未移植平台：保留 `cfg` 可扩展性，真正切换时给出可读陷阱而不是静默失败。
    ///
    /// # Safety
    ///
    /// 与已移植平台保持同一 ABI（`from_sp`/`to_sp` 由调度器按栈槽给出）；本实现只 trap，
    /// 不读写这两个指针。
    pub(crate) unsafe extern "C" fn qlrt_task_switch(_from_sp: *mut *mut u8, _to_sp: *mut u8) {
        crate::fiber::trap::trap(
            "fiber context switching is not implemented for this target yet (S0 supports x86_64 Windows only)",
        )
    }

    /// 未移植平台永远走不到 bootstrap（switch 已经 trap），保留符号保持接口一致。
    ///
    /// # Safety
    ///
    /// 与已移植平台保持同一 ABI（无参数）；本实现只 trap，不触碰栈或寄存器。
    pub(crate) unsafe extern "C" fn qlrt_task_bootstrap() {
        crate::fiber::trap::trap("fiber bootstrap trampoline is unavailable on this target")
    }
}

pub(crate) use platform::{qlrt_task_bootstrap as bootstrap, qlrt_task_switch as switch};
