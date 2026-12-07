//! 裸机故障处理器：MemManage（MPU 守卫带命中）与 HardFault 的确定性诊断（S5.3b）。
//!
//! 这两个入口由 `platform/bare/vectors.c` 的向量表槽 4（MemManage）与槽 3
//! （HardFault）直接引用，作为 ql-runtime 静态库的强符号提供——与 SVC/PendSV 的
//! 接线方式相同。诊断走 semihosting（`SYS_WRITEC`），随后用 `SYS_EXIT_EXTENDED`
//! 以**固定退出码**结束 QEMU/调试会话，而不是停在 `Default_Handler` 的笼统
//! "exit 1" 上：
//!
//! - MemManage（守卫带命中，数据访问违例）：固定退出码 **3**；
//! - HardFault（含 BusFault/其它异常升级上来）：固定退出码 **1**（保持 S5.0
//!   的既有契约；`examples/bare-mmio/negative.ql` 的矩阵断言依赖 exit==1）。
//!
//! 为什么 MemManage 要单独一个码：矩阵必须能区分"MPU 抓到了野写"（exit 3 +
//! 精确故障地址）与"程序自己踩了总线错误"（exit 1）。只打印文字不区分退出码，
//! 外部驱动就没法在退出码通道上验证保护真的生效了（S5.3 R3 的教训：trap 曾经
//! 走 SYS_EXIT 0，只看退出码会误判）。

#[cfg(target_os = "none")]
use core::fmt::Write as _;

#[cfg(target_os = "none")]
use crate::foundation::message::{TRAP_LINE_BYTES, TrapLine};

#[cfg(target_os = "none")]
use super::trap;

/// MPU 守卫带命中的固定退出码。
pub(crate) const EXIT_MPU_GUARD_VIOLATION: u32 = 3;
/// 未处理异常的固定退出码（与 S5.0 的 `Default_Handler` 一致）。
pub(crate) const EXIT_HARD_FAULT: u32 = 1;

#[cfg(target_os = "none")]
const SCB_CFSR: *const u32 = 0xE000_ED28 as *const u32;
#[cfg(target_os = "none")]
const SCB_HFSR: *const u32 = 0xE000_ED2C as *const u32;
#[cfg(target_os = "none")]
const SCB_MMFAR: *const u32 = 0xE000_ED34 as *const u32;
/// MMFSR.MMARVALID：MMFAR 里的地址有效。
#[cfg(target_os = "none")]
const MMFSR_MMARVALID: u32 = 1 << 7;
/// MMFSR.DACCVIOL：数据访问违例（读写都算；守卫带命中的就是它）。
#[cfg(target_os = "none")]
const MMFSR_DACCVIOL: u32 = 1 << 1;
/// MMFSR.IACCVIOL：取指违例。
#[cfg(target_os = "none")]
const MMFSR_IACCVIOL: u32 = 1 << 0;

/// MemManage 异常入口（向量表槽 4）。
///
/// 一次写入 no-access 守卫带会在这里被捕获：MMFSR.DACCVIOL=1、MMFAR=被写的
/// 地址。诊断行形如：
///
/// ```text
/// bare-metal MPU guard violation: data access at 0x20001000 (CFSR=0x00000082)
/// ```
///
/// 然后以退出码 3 结束。
#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
pub extern "C" fn MemManage_Handler() -> ! {
    // SAFETY: SCB 寄存器固定在 PPB 地址；故障处理器里只读它们。
    let cfsr = unsafe { core::ptr::read_volatile(SCB_CFSR) };
    let mmfsr = cfsr & 0xFF;
    let mut line = TrapLine::<TRAP_LINE_BYTES>::new();
    let access = if mmfsr & MMFSR_DACCVIOL != 0 {
        "data access"
    } else if mmfsr & MMFSR_IACCVIOL != 0 {
        "instruction fetch"
    } else {
        "unstacking/stacking"
    };
    if mmfsr & MMFSR_MMARVALID != 0 {
        // SAFETY: MMARVALID=1 时 MMFAR 有效。
        let address = unsafe { core::ptr::read_volatile(SCB_MMFAR) };
        let _ = write!(
            line,
            "bare-metal MPU guard violation: {access} to a no-access fiber-stack guard band at \
             0x{address:08x} (CFSR=0x{cfsr:08x})"
        );
    } else {
        let _ = write!(
            line,
            "bare-metal MPU guard violation: {access} struck a protected stack guard band \
             (CFSR=0x{cfsr:08x}, no fault address)"
        );
    }
    trap::trap_with_exit_code(line.as_str(), EXIT_MPU_GUARD_VIOLATION)
}

/// HardFault 异常入口（向量表槽 3）。
///
/// 保持 S5.0 的退出码 1，但补上 HFSR/CFSR 诊断：于是"总线错误升级成 HardFault"
/// 与"守卫带命中"在三条通道上都可区分（退出码 1 vs 3，以及文字不同）。
#[cfg(target_os = "none")]
#[unsafe(no_mangle)]
pub extern "C" fn HardFault_Handler() -> ! {
    // SAFETY: SCB 寄存器固定在 PPB 地址；故障处理器里只读它们。
    let hfsr = unsafe { core::ptr::read_volatile(SCB_HFSR) };
    let cfsr = unsafe { core::ptr::read_volatile(SCB_CFSR) };
    let mut line = TrapLine::<TRAP_LINE_BYTES>::new();
    let _ = write!(
        line,
        "bare-metal hard fault: HFSR=0x{hfsr:08x} CFSR=0x{cfsr:08x} (unhandled exception; \
         unhandled data access violations and bus errors escalate here)"
    );
    trap::trap_with_exit_code(line.as_str(), EXIT_HARD_FAULT)
}
