//! 裸机静态栈区落点（S5.2 / concurrency.md §9 B-02）。
//!
//! S5.1 的 `StackPool` 自己持有 `[StackSlot<SLOT_BYTES>; SLOTS]`，那段内存落在
//! `.bss`。S5.2 要求：
//!
//! 1. 栈区落到链接脚本预留的独立段（`platform/bare/link.ld` 已有
//!    `.ql_stacks (NOLOAD)` 与 `__ql_stacks_start/end`），后续 MPU 可以把整段设成
//!    "不可执行、只允许本任务访问"的守卫，不和其他 `.bss` 混在一起；
//! 2. 栈池只保存指针，水位/哨兵逻辑复用 `foundation::stack_pool`。
//!
//! 因此这里用一个 `#[link_section = ".ql_stacks"]` 的静态数组提供全部栈内存：
//! 容量 = `QL_BARE_STACK_SLOTS * stride`，其中 `stride` 是槽大小加守卫带
//! （S5.3b，见 [`GUARD_BYTES`]）再按 32 字节对齐；数组 32 字节对齐，满足 MPU
//! region 的地址对齐要求与异常帧的 16 字节对齐要求。

use super::{STACK_BYTES, STACK_SLOTS};

use crate::foundation::stack_pool::{arena_bytes_for, stride_for};

/// 每个 fiber 栈槽前方的守卫带字节数（S5.3b）。
///
/// 为什么是 256 而不是 MPU 的最小粒度 32：
///
/// - 守卫带是纯填充，裸机后端把每个槽的守卫带编程成一个 no-access MPU region；
///   32 字节只能挡住"刚好擦过金丝雀"的几个字，而一次真实的下溢通常至少是
///   一整个栈帧（几十到几百字节），256 字节把可检测窗口拉大到一帧量级；
/// - 代价是每个槽 256 字节 RAM：默认 4 槽 = 1 KiB。mps2-an385 上 16 KiB RAM
///   里 .ql_stacks 从 8 KiB 涨到 9 KiB，仍给根栈（MSP）留约 2.4 KiB；
/// - 256 是 2 的幂（MPU region 大小必须是 2 的幂），并且槽间距 `2048 + 256`
///   天然 32 字节对齐。
///
/// 超过 256 字节的下溢会越过守卫带落进前一个槽/arena 之外，MPU 抓不到——这是
/// 本方案的已知盲区，由"切换时采样 SP 越界"与"金丝雀"在之后补刀（见报告）。
pub(crate) const GUARD_BYTES: usize = 256;

/// 槽间距：槽大小 + 守卫带，向上取整到 32 字节（MPU region 对齐）。
pub(crate) const fn stride() -> usize {
    stride_for(STACK_BYTES, GUARD_BYTES)
}

/// 一块 32 字节对齐的静态内存；`[u8; N]` 本身只有 1 字节对齐，包一层才够
/// （MPU region 基址要求 32 字节对齐，异常帧要求 16 字节对齐）。
#[repr(align(32))]
pub(crate) struct StackArena<const BYTES: usize>([u8; BYTES]);

/// 全部 fiber 栈所在的静态区，落在链接脚本的 `.ql_stacks` 段。
///
/// 零初始化 → 链接器把它当 `NOLOAD` 段处理，只占 RAM 不占 flash（`link.ld` 里
/// 该段标记为 `(NOLOAD)`）。`#[used]` 不必要：地址被运行时代码取用，链接器
/// 不会把这段当死数据回收；真正的保活由链接脚本的段规则负责。
#[unsafe(link_section = ".ql_stacks")]
static mut STACK_ARENA: StackArena<{ arena_bytes_for(STACK_SLOTS, STACK_BYTES, GUARD_BYTES) }> =
    StackArena([0; arena_bytes_for(STACK_SLOTS, STACK_BYTES, GUARD_BYTES)]);

/// 栈区基址，交给 [`crate::foundation::stack_pool::StackPool::new`]。
///
/// `const fn` 里取 `static mut` 的裸地址（`&raw mut`），不创建引用、不触发
/// `static_mut_refs` 诊断，也能直接用于 `const` 初始化的调度器实例。
pub(crate) const fn arena_base() -> *mut u8 {
    core::ptr::addr_of_mut!(STACK_ARENA) as *mut u8
}

/// 栈区总字节数（诊断/报告用）。
pub(crate) const fn arena_bytes() -> usize {
    arena_bytes_for(STACK_SLOTS, STACK_BYTES, GUARD_BYTES)
}

/// 守卫带 `index` 的起点（MPU 初始化用）；调用方按 `STACK_SLOTS` 校验下标。
pub(crate) fn guard_base(index: usize) -> *mut u8 {
    // SAFETY: `index < STACK_SLOTS`，守卫带在 arena 内。
    unsafe { arena_base().add(index * stride()) }
}
