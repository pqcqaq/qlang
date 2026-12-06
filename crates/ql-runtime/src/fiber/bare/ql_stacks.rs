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
//! 容量 = `QL_BARE_STACK_SLOTS * QL_BARE_STACK_BYTES`（构建期常量，`build.rs`
//! 已校验预算）。数组 16 字节对齐，满足 `StackPool::new` 与异常帧的对齐要求。

use super::{STACK_BYTES, STACK_SLOTS};

/// 一块 16 字节对齐的静态内存；`[u8; N]` 本身只有 1 字节对齐，包一层才够。
#[repr(align(16))]
pub(crate) struct StackArena<const BYTES: usize>([u8; BYTES]);

/// 全部 fiber 栈所在的静态区，落在链接脚本的 `.ql_stacks` 段。
///
/// 零初始化 → 链接器把它当 `NOLOAD` 段处理，只占 RAM 不占 flash（`link.ld` 里
/// 该段标记为 `(NOLOAD)`）。`#[used]` 不必要：地址被运行时代码取用，链接器
/// 不会把这段当死数据回收；真正的保活由链接脚本的段规则负责。
#[unsafe(link_section = ".ql_stacks")]
static mut STACK_ARENA: StackArena<{ STACK_SLOTS * STACK_BYTES }> =
    StackArena([0; STACK_SLOTS * STACK_BYTES]);

/// 栈区基址，交给 [`crate::foundation::stack_pool::StackPool::new`]。
///
/// `const fn` 里取 `static mut` 的裸地址（`&raw mut`），不创建引用、不触发
/// `static_mut_refs` 诊断，也能直接用于 `const` 初始化的调度器实例。
pub(crate) const fn arena_base() -> *mut u8 {
    core::ptr::addr_of_mut!(STACK_ARENA) as *mut u8
}

/// 栈区总字节数（诊断/报告用）。
pub(crate) const fn arena_bytes() -> usize {
    STACK_SLOTS * STACK_BYTES
}
