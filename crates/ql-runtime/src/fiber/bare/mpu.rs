//! Cortex-M3 MPU 守卫带（S5.3b / `docs/design/concurrency.md` §11.11）。
//!
//! # 方案：静态守卫带，不按 fiber 动态改 region
//!
//! 每个 fiber 栈槽前方预留一段纯填充（[`ql_stacks::GUARD_BYTES`]），首次 spawn
//! 时把每个槽的守卫带编程成一个 no-access MPU region，此后**从不修改**：
//!
//! - 槽内可读写（`PRIVDEFENA` 让特权态访问未覆盖区域按默认内存映射通过），
//!   守卫带不属于任何槽的 `[base, end)`，运行时正常路径永远不碰它；
//! - 于是"不经过 SP 的野写"（悬垂指针、越界索引、润色过的地址）在**产生写/
//!   读的那一拍**就触发 MemManage，而不是等切换采样 SP 或释放查金丝雀时才
//!   事后发现；
//! - 切换路径**零开销**：`switch.rs` 的切换体一行没改，每次切换不需要重编程
//!   region。代价只有首次 spawn 时 `SLOTS × 3` 次寄存器写。
//!
//! 为什么不按"当前运行 fiber"在切换时更新 region（动态方案）：动态方案只需 1
//! 个 region，能覆盖任意多槽；但每次切换都要写 RNR/RBAR/RASR + DSB/ISB（M3
//! 上约十几个周期），把开销放进最热的切换路径，而且"切换窗口内 region 指向旧
//! fiber"本身就是新的失效模式。本板 RAM 只够 7 个 2 KiB 槽，region 数（8）不是
//! 瓶颈，所以选静态方案（对比见 §11.11 表格）。
//!
//! # 限制（已写进报告）
//!
//! - 守卫带 256 字节：下溢超过 256 字节会越过守卫带，MPU 抓不到（切换采样 SP
//!   与金丝雀仍会在之后报 `StackOverflow`/`CanaryOverwritten`）；
//! - 只保护 fiber 栈，不隔离 `.bss`/`.data`，也不保护根上下文/异常用的 MSP 栈
//!   （它在 RAM 顶端，无"槽边界"可言）；
//! - region 数少于槽数（`STACK_SLOTS > min(DREGION, 8)`）时只保护前面的槽；
//!   没有 MPU 的核（`DREGION == 0`）自动退化为 S5.2 的哨兵方案，**不打印任何
//!   东西**（正常路径必须保持 stderr 干净，矩阵有 `stderr-empty` 断言）。

#[cfg(target_arch = "arm")]
use super::ql_stacks;
#[cfg(target_arch = "arm")]
use super::STACK_SLOTS;

#[cfg(target_arch = "arm")]
use super::trap;

#[cfg(target_arch = "arm")]
const MPU_TYPE: *const u32 = 0xE000_ED90 as *const u32;
#[cfg(target_arch = "arm")]
const MPU_CTRL: *mut u32 = 0xE000_ED94 as *mut u32;
#[cfg(target_arch = "arm")]
const MPU_RNR: *mut u32 = 0xE000_ED98 as *mut u32;
#[cfg(target_arch = "arm")]
const MPU_RBAR: *mut u32 = 0xE000_ED9C as *mut u32;
#[cfg(target_arch = "arm")]
const MPU_RASR: *mut u32 = 0xE000_EDA0 as *mut u32;
#[cfg(target_arch = "arm")]
const SCB_SHCSR: *mut u32 = 0xE000_ED24 as *mut u32;

#[cfg(target_arch = "arm")]
const MPU_CTRL_ENABLE: u32 = 1 << 0;
#[cfg(target_arch = "arm")]
const MPU_CTRL_PRIVDEFENA: u32 = 1 << 2;
#[cfg(target_arch = "arm")]
const SHCSR_MEMFAULTENA: u32 = 1 << 16;
/// RASR[28]：region 不可执行。守卫带本来也不该被取指。
#[cfg(target_arch = "arm")]
const RASR_XN: u32 = 1 << 28;

#[cfg(target_arch = "arm")]
static mut READY: bool = false;

/// RASR.SIZE 编码：region 字节数 = `2^(SIZE+1)`。`bytes` 必须是 2 的幂且 ≥32。
#[cfg(target_arch = "arm")]
const fn size_field(bytes: usize) -> u32 {
    let mut field = 0u32;
    let mut size = 32usize;
    while size < bytes {
        size <<= 1;
        field += 1;
    }
    field
}

/// 首次 `spawn` 时调用一次（在 `with_bare` 的 `PRIMASK` 临界区里，避免初始化
/// 到一半被 PendSV 抢占、另一个 fiber 看到半成品状态）。
#[cfg(target_arch = "arm")]
pub(crate) fn ensure_ready() {
    // SAFETY: 只在临界区里调用，单核无并发；`READY` 只在这里写。
    if unsafe { READY } {
        return;
    }
    unsafe { READY = true };

    // SAFETY: SCB/MPU 寄存器固定在 PPB 地址，读写只影响本核。
    let dregion = (unsafe { core::ptr::read_volatile(MPU_TYPE) } >> 8) & 0xFF;
    if dregion == 0 {
        // 核上没有 MPU：保持 S5.2 的哨兵方案。静默，不从正常路径输出。
        return;
    }

    let arena = ql_stacks::arena_base() as usize;
    // MPU region 基址必须按 region 大小对齐（≤256 字节时 32 字节对齐即可）。
    if arena % 32 != 0 || ql_stacks::GUARD_BYTES % 32 != 0 || !ql_stacks::GUARD_BYTES.is_power_of_two()
    {
        trap::trap_text(
            "bare-metal MPU: stack arena or guard band is not correctly aligned for an MPU region",
        );
    }

    let guarded = core::cmp::min(dregion as usize, STACK_SLOTS);
    let size = size_field(ql_stacks::GUARD_BYTES);
    // no-access：AP = 000，特权/非特权都不可读写；属性位（TEX/S/C/B）对
    // no-access region 没有意义，保持 0（strongly-ordered）。

    // SAFETY: PPB 寄存器写入；关 MPU → 重写 region → 打开 MPU 的顺序保证没有
    // 半成品 region 生效。
    unsafe {
        core::ptr::write_volatile(MPU_CTRL, 0);
        barrier();
        for index in 0..guarded {
            let guard = ql_stacks::guard_base(index) as u32;
            core::ptr::write_volatile(MPU_RNR, index as u32);
            core::ptr::write_volatile(MPU_RBAR, guard);
            core::ptr::write_volatile(MPU_RASR, 1 | (size << 1) | RASR_XN);
        }
        // MemManage 必须在 HardFault 之前使能，否则守卫带命中的写会升级成
        // HardFault，丢掉 MMFSR/MMFAR 的精确诊断。
        let shcsr = core::ptr::read_volatile(SCB_SHCSR);
        core::ptr::write_volatile(SCB_SHCSR, shcsr | SHCSR_MEMFAULTENA);
        // HFNMIENA=0：HardFault/NMI 处理期间 MPU 关闭，故障诊断本身不会再触发
        // 一次保护——故障处理器必须永远能跑起来。
        core::ptr::write_volatile(MPU_CTRL, MPU_CTRL_ENABLE | MPU_CTRL_PRIVDEFENA);
        barrier();
    }
}

/// 非 ARM 目标（宿主上 `cargo check --features bare` 的类型检查）没有 MPU。
#[cfg(not(target_arch = "arm"))]
pub(crate) fn ensure_ready() {}

#[cfg(target_arch = "arm")]
fn barrier() {
    // SAFETY: 只发屏障指令，不碰内存。
    unsafe {
        core::arch::asm!("dsb", "isb", options(nomem, nostack));
    }
}
