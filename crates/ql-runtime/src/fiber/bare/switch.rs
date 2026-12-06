//! Cortex-M3 真上下文切换（S5.2 / concurrency.md §9 B-03）。
//!
//! S5.1 只把"新任务初始栈帧"写好并把一切需要真正切换的分支打成诊断陷阱
//! （`trap_switch`）。S5.2 在这里补上真正的切换：**进入异常时硬件已经把
//! r0–r3/r12/lr/pc/xPSR 压在当前线程栈上**（fiber 用 PSP、根上下文用 MSP），
//! 切换体只需要保存 AAPCS 非易失寄存器 r4–r11（外加 PRIMASK），再恢复目标
//! 上下文的保存区并 `bx lr` 交给异常返回完成"换栈"。
//!
//! # 协议（谁在什么时候做什么）
//!
//! 1. Rust 侧（任务上下文、临界区里）把目标槽位装进 [`SWITCH_SLOTS`]：
//!    - `out_sp`：**当前** fiber 的保存区地址槽；当前是根上下文时为 null
//!      （根上下文的保存区固定是 [`ROOT_SAVE`]）；
//!    - `in_sp`：**目标**保存区基址（fiber 的保存区地址，或 [`ROOT_SAVE`]）；
//!    - `target_is_root`：目标是根上下文（恢复时不动 PSP）。
//! 2. Rust 侧退出临界区后触发切换：
//!    - 显式切换（spawn/join/yield/park 导致）：执行 `svc 0`；
//!    - 中断里 `qlrt_task_wake` 造成的延迟切换：置位 `ICSR.PENDSVSET`，由
//!      PendSV 在中断返回时执行（B-03 "唤醒 MUST 延迟到 PendSV 执行"）。
//! 3. 切换体（异常上下文）先保存当前上下文（见上），再恢复目标上下文，
//!    `bx lr` 用目标自己的 EXC_RETURN 返回线程模式。
//!
//! # 保存区布局
//!
//! 布局由 [`crate::foundation::switch_frame`] 固定：`[r4–r11][PRIMASK][pad]`，
//! 其下紧跟硬件异常帧。fiber 的保存区在它自己的栈上（PSP - 40），根的保存区是
//! 静态 [`ROOT_SAVE`]（10 个字：r4–r11、EXC_RETURN、PRIMASK）。
//!
//! # 为什么可以一个切换体同时服务 SVC 与 PendSV
//!
//! 两者都以异常身份进入、`lr` 都是 EXC_RETURN；线程模式的栈选择（MSP/PSP）由
//! `lr` 的 bit2 给出，所以保存路径不需要区分"是谁触发的切换"。恢复路径只依赖
//! [`SWITCH_SLOTS`] 里装好的目标，因此中断里可以先"装槽位 + 挂 PendSV"，真正
//! 换栈留到 PendSV。
//!
//! # 对齐
//!
//! 线程栈顶 16 对齐，保存区 40 字节，硬件帧 32 字节：保存区基址与异常帧起始都
//! 是 8 的倍数，异常返回的 SP 对齐检查（bit2）恒通过。

use crate::foundation::switch_frame::{EXC_RETURN_THREAD_MSP, SOFTWARE_SAVE_AREA_BYTES};

#[cfg(not(target_arch = "arm"))]
use super::trap;

/// 根上下文保存区字数：r4–r11（8）+ PRIMASK（1）+ EXC_RETURN（1）。
pub(crate) const ROOT_SAVE_WORDS: usize = 10;
/// 根上下文保存区字节数。
pub(crate) const ROOT_SAVE_BYTES: usize = ROOT_SAVE_WORDS * 4;
/// 根保存区里 PRIMASK 的字节偏移（与 fiber 保存区的前 9 个字保持一致）。
pub(crate) const ROOT_SAVE_PRIMASK_OFFSET: usize = 32;
/// 根保存区里 EXC_RETURN 的字节偏移（仅根有；fiber 的 EXC_RETURN 恒为
/// [`super::switch_frame::EXC_RETURN_THREAD_PSP`]）。
pub(crate) const ROOT_SAVE_EXC_RETURN_OFFSET: usize = 36;

/// 一次切换要交给异常上下文的目标槽位。
///
/// 布局被汇编按固定偏移读取：`out_sp` 在 0、`in_sp` 在 4、`target_is_root` 在 8。
#[repr(C)]
pub(crate) struct SwitchSlots {
    /// 当前 fiber 的保存区地址槽；根上下文为 null。
    pub(crate) out_sp: *mut *mut u8,
    /// 目标保存区基址（fiber 保存区或 [`ROOT_SAVE`]）。
    pub(crate) in_sp: usize,
    /// 目标是否根上下文（非 0 = 根）。
    pub(crate) target_is_root: u32,
}

/// 切换槽位的单例。
///
/// 只在临界区里写、在异常上下文里读；单核裸机上不存在并发写。
static mut SWITCH_SLOTS: SwitchSlots = SwitchSlots {
    out_sp: core::ptr::null_mut(),
    in_sp: 0,
    target_is_root: 0,
};

/// 根上下文的保存区：`[r4–r11][EXC_RETURN][PRIMASK]`。
static mut ROOT_SAVE: [u32; ROOT_SAVE_WORDS] = [0; ROOT_SAVE_WORDS];

// 汇编按这几个固定偏移访问，编译期锁死布局；改布局必须同时改 switch_frame。
const _: () = assert!(core::mem::size_of::<SwitchSlots>() == 12);
const _: () = assert!(core::mem::offset_of!(SwitchSlots, out_sp) == 0);
const _: () = assert!(core::mem::offset_of!(SwitchSlots, in_sp) == 4);
const _: () = assert!(core::mem::offset_of!(SwitchSlots, target_is_root) == 8);
const _: () = assert!(ROOT_SAVE_BYTES == SOFTWARE_SAVE_AREA_BYTES);

/// 触发一次切换的方式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Trigger {
    /// 显式切换：立即 `svc`（任务上下文里，临界区之外调用）。
    Service,
    /// 延迟切换：置 PendSV 挂起位，中断返回时执行（中断里 `wake` 用）。
    Pended,
}

/// 根上下文保存区地址，供调度器把"目标是根"装进槽位。
pub(crate) fn root_save_address() -> usize {
    core::ptr::addr_of_mut!(ROOT_SAVE) as usize
}

/// 在临界区里安装一次切换的目标（不自触发）。
///
/// # Safety
///
/// `out_sp` 在"当前是 fiber"时必须指向该 fiber 记录里的 `sp` 槽且保持有效；
/// `in_sp` 必须是有效的保存区基址。两者都由调度器在临界区里构造，调用方不得
/// 自己拼地址。
pub(crate) unsafe fn install(out_sp: *mut *mut u8, in_sp: usize, target_is_root: bool) {
    // SAFETY: 调用方按上述不变量构造；单核裸机、临界区内无并发写。
    let slots = unsafe { &mut *core::ptr::addr_of_mut!(SWITCH_SLOTS) };
    slots.out_sp = out_sp;
    slots.in_sp = in_sp;
    slots.target_is_root = u32::from(target_is_root);
}

/// 触发一次切换；返回时说明"本上下文被重新调回来了"。
///
/// 调用方必须已经退出临界区（SVC 前不能让 PRIMASK 关着，否则目标上下文第一
/// 条指令前的中断会被一起关掉；PRIMASK 的恢复由切换体按上下文保存/恢复）。
pub(crate) fn raise(trigger: Trigger) {
    #[cfg(target_arch = "arm")]
    match trigger {
        Trigger::Service => {
            // SAFETY: `svc` 只把控制流交给 SVC_Handler，不读写内存；异常返回后
            // 从下一条指令继续（那时已经是"被切回来的上下文"）。
            unsafe { core::arch::asm!("svc 0", options(nostack)) };
        }
        Trigger::Pended => {
            // SAFETY: ICSR 是 NVIC 的系统寄存器；写 1 到 PENDSVSET 位只挂起
            // PendSV，不改其他位（写 0 的位无副作用）。
            unsafe {
                core::ptr::write_volatile(0xE000_ED04 as *mut u32, 1 << 28);
                core::arch::asm!("dsb", "isb", options(nostack));
            }
        }
    }
    #[cfg(not(target_arch = "arm"))]
    {
        let _ = trigger;
        // 非 ARM 目标只是让 `--features bare` 在宿主上可类型检查；真切换只有
        // Cortex-M 实现，这里必须显式失败而不是返回伪造结果。
        trap::trap(
            "bare-metal runtime: context switching is only implemented for Cortex-M \
             (thumbv7m-none-eabi); build this program for the host platform instead",
        )
    }
}

/// 切换体：保存当前上下文、恢复目标上下文、`bx lr`。
///
/// 它是 naked 函数：不生成 prologue/epilogue，寄存器状态完全由下面的汇编决定。
/// SVC_Handler/PendSV_Handler 用 `b` 跳进来（不是 `bl`），因此 `lr` 保持异常
/// 进入时的 EXC_RETURN。
#[cfg(target_arch = "arm")]
#[unsafe(naked)]
unsafe extern "C" fn switch_body() {
    // 说明：
    // - `tst lr,#4`：bit2 = 1 表示被打断的线程用 PSP（fiber），0 表示用 MSP（根）；
    // - 保存 fiber：psp - 40 起写 r4–r11 + PRIMASK，把保存区地址写进 *out_sp；
    // - 保存根：固定写 ROOT_SAVE（r4–r11 @0、PRIMASK @32、EXC_RETURN @36）；
    // - 恢复：先 ldmia r4–r11，再按目标类型恢复 PSP/EXC_RETURN 与 PRIMASK，
    //   `dsb/isb` 后 `bx lr` 交给异常返回。
    core::arch::naked_asm!(
        r#"
        .syntax unified
        .thumb
        tst     lr, #4
        bne     1f
        // ---- 当前是根上下文（线程模式 MSP）----
        movw    r0, #:lower16:{root}
        movt    r0, #:upper16:{root}
        mrs     r3, primask
        stmia   r0, {{r4-r11}}
        str     r3, [r0, #32]
        str     lr, [r0, #36]
        b       2f
    1:
        // ---- 当前是 fiber（线程模式 PSP）----
        mrs     r0, psp
        mrs     r3, primask
        subs    r0, r0, #40
        stmia   r0, {{r4-r11}}
        str     r3, [r0, #32]
        movw    r1, #:lower16:{slots}
        movt    r1, #:upper16:{slots}
        ldr     r2, [r1]
        str     r0, [r2]
    2:
        // ---- 恢复目标上下文 ----
        movw    r1, #:lower16:{slots}
        movt    r1, #:upper16:{slots}
        ldr     r0, [r1, #4]
        ldr     r2, [r1, #8]
        ldmia   r0, {{r4-r11}}
        ldr     r3, [r0, #32]
        cbnz    r2, 3f
        // fiber：PSP = 硬件帧起始（保存区 + 40），EXC_RETURN 恒为 THREAD_PSP。
        adds    r2, r0, #40
        msr     psp, r2
        msr     primask, r3
        movw    lr, #0xFFFD
        movt    lr, #0xFFFF
        b       4f
    3:
        // 根：不动 PSP，EXC_RETURN 从 ROOT_SAVE 的 EXC_RETURN 槽取（THREAD_MSP）。
        msr     primask, r3
        ldr     lr, [r0, #36]
    4:
        dsb
        isb
        bx      lr
        "#,
        root = sym ROOT_SAVE,
        slots = sym SWITCH_SLOTS,
    )
}

/// SVC 处理入口：显式切换（spawn/join/yield/park 路径）。
///
/// 符号名是 Cortex-M 的架构约定（向量表槽 11），由平台的启动代码/向量表引用；
/// 运行时只提供强符号，不安装向量表。
#[cfg(target_arch = "arm")]
#[unsafe(no_mangle)]
#[unsafe(naked)]
unsafe extern "C" fn SVC_Handler() {
    // 必须是**裸函数 + 尾跳转**：硬件进入异常时 lr = EXC_RETURN，切换体末尾的
    // `bx lr` 靠它完成异常返回。普通 Rust 函数会先 `push {r7, lr}` 再 `bl`，
    // lr 被覆盖成返回地址，`bx lr` 就跳不回硬件展开路径了。
    core::arch::naked_asm!("b {body}", body = sym switch_body);
}

/// PendSV 处理入口：延迟切换（中断里 `qlrt_task_wake` 之后）。
///
/// 符号名是 Cortex-M 的架构约定（向量表槽 14）。向量表目前仍指向
/// `Default_Handler`（platform/bare/vectors.c 属 S5.0 平台切片），S5.2 的接线
/// 需要平台切片把槽 11/14 改成 `SVC_Handler`/`PendSV_Handler`；本 crate 只保证
/// 两个强符号就位，链接时不重复定义。
#[cfg(target_arch = "arm")]
#[unsafe(no_mangle)]
#[unsafe(naked)]
unsafe extern "C" fn PendSV_Handler() {
    // 同 `SVC_Handler`：裸函数 + 尾跳转，保持 lr = EXC_RETURN 交给 `bx lr`。
    core::arch::naked_asm!("b {body}", body = sym switch_body);
}

// 编译期提醒：ROOT_SAVE 的 EXC_RETURN 槽一定写的是 THREAD_MSP。这里只是让
// 常量在非汇编路径也可被引用（诊断/单测说明用）。
const _: () = assert!(EXC_RETURN_THREAD_MSP == 0xFFFF_FFF9);
