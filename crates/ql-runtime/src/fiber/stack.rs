//! fiber 栈的分配、保护页与溢出检测。
//!
//! S3 起栈的安全边界分两层（S-01/S-02，见 `crates/ql-runtime/task.md`）：
//!
//! 1. **保护页（首选）。** Windows 用 `VirtualAlloc` + `PAGE_GUARD`，Linux 用
//!    `mmap` + `mprotect(PROT_NONE)`，在栈底（低地址端）留一页不可访问内存。
//!    栈溢出会先撞上保护页，由 OS 直接终止进程——fail-closed，不会静默写坏
//!    相邻分配。Windows 的 `PAGE_GUARD` 是"一次性"的：命中后 OS 清掉 guard 位
//!    并抛 `STATUS_GUARD_PAGE_VIOLATION`，运行时没有 SEH，因此这一路的终止由
//!    系统完成，不打 `qlang runtime trap` 诊断。
//! 2. **红区检查（可移植兜底）。** 保护页不可用（非 Windows/Linux、分配失败、
//!    或显式关闭）时退化为普通堆分配：栈底保留 `RED_ZONE_LEN` 字节红色警戒区，
//!    切换/入口处检查已保存的栈指针不能落进红区，同时保留 16 字节金丝雀。
//!    这条路径能给出确定的 `stack overflow in fiber #N` 陷阱文本。
//!
//! 两条路径都不改变正常路径语义：栈仍然固定大小、MUST NOT 增长（S-01）。

use std::alloc::{Layout, alloc, dealloc};
use std::ptr;

/// 默认 fiber 栈大小：16 KiB（与 task-131 规格一致）。
pub(crate) const DEFAULT_STACK_SIZE: usize = 16 * 1024;
/// 允许的最小栈：再小连启动帧都放不下。
pub(crate) const MIN_STACK_SIZE: usize = 4 * 1024;

/// 栈底金丝雀长度与填充字节。
const CANARY_LEN: usize = 16;
const CANARY_BYTE: u8 = 0xA5;
/// 无保护页时的红色警戒区：栈指针落进这段就判定为溢出。
///
/// 取 256 字节是为了容纳一次最深调用帧（切换保存区 232 字节需要额外 shadow
/// space），给检查留出确定余量；它只会让"临近溢出"的判定更早，不会误伤正常帧。
const RED_ZONE_LEN: usize = 256;
/// 保护页大小（两种支持平台的页大小）。
const PAGE_SIZE: usize = 4096;

/// 栈的底层分配方式，决定释放时走哪个 API。
#[derive(Clone, Copy, PartialEq, Eq)]
enum AllocationKind {
    /// 保护页 + OS 虚拟内存（`VirtualAlloc` / `mmap`）。
    Guarded,
    /// 普通堆分配，栈底是红区 + 金丝雀。
    Heap,
}

/// 本线程缓存的已回收默认栈上限。
///
/// 64 块 ×（16 KiB 栈 + 4 KiB 保护页）≈ 1.25 MiB 虚拟地址空间，足够覆盖
/// 常见的并发峰值，又不会让短命进程为了复用而长期占着大量内存（S-03）。
const STACK_CACHE_CAPACITY: usize = 64;

thread_local! {
    /// 已回收的 fiber 栈缓存（只在同一线程内复用，避免跨线程所有权问题）。
    static STACK_CACHE: std::cell::RefCell<Vec<Stack>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 保护页开关：默认开启，`QL_RT_STACK_GUARD=off` 强制走红区兜底路径。
///
/// 这是给测试/受限平台留的诊断开关（不是公开契约），只在进程内读一次。
fn guard_pages_enabled() -> bool {
    use std::sync::OnceLock;
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| match std::env::var("QL_RT_STACK_GUARD") {
        Ok(value) => value != "off",
        Err(_) => true,
    })
}

fn take_cached_stack() -> Option<Stack> {
    STACK_CACHE
        .with(|cache| cache.borrow_mut().pop())
        .filter(|stack| !stack.allocation.is_null())
}

fn recycle_cached_stack(stack: Stack) {
    STACK_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() < STACK_CACHE_CAPACITY {
            cache.push(stack);
        }
        // 超出上限时这里 drop(stack)，由 Drop 释放底层分配。
    });
}
/// 一块固定大小的 fiber 栈。
pub(crate) struct Stack {
    /// 可用栈的最低字节（保护页/红区之后），栈从这里向高地址成长生效，
    /// 即 `[base, base + size)` 是 fiber 能写的范围。
    base: *mut u8,
    /// 可用栈字节数（不含保护页/红区）。
    size: usize,
    /// 实际分配起点：`base - guard`，释放时要交还给对应 API。
    allocation: *mut u8,
    /// `allocation` 的总字节数：`guard + size`（Guarded 时按页取整后可能更大）。
    allocation_size: usize,
    /// 栈底保护字节数（保护页或红区）。
    guard: usize,
    kind: AllocationKind,
}

impl Stack {
    /// 分配一块栈：`requested == 0` 用默认大小，过小请求会被抬到最小大小，
    /// 并按 16 字节向上取整。保护页不可用时自动退化为红区分配。
    pub(crate) fn allocate(requested: usize) -> Self {
        let size = if requested == 0 {
            DEFAULT_STACK_SIZE
        } else {
            requested.max(MIN_STACK_SIZE)
        };
        let size = (size + 15) & !15;
        // S-03（SHOULD 复用栈）：默认大小的栈优先从本线程的缓存池里取。
        // 保护页分配要走一次 VirtualAlloc/mmap，单次约 4 μs；不缓存会让
        // 每次 `go` 都付这笔钱。缓存只存本线程、只在默认大小时命中。
        if size == DEFAULT_STACK_SIZE
            && let Some(mut cached) = take_cached_stack()
        {
            cached.write_canary();
            return cached;
        }
        if let Some(guarded) = allocate_guarded(size) {
            guarded.write_canary();
            return guarded;
        }
        let stack = allocate_heap(size);
        stack.write_canary();
        stack
    }

    /// 栈顶（高地址端），16 字节对齐；栈从高地址向低地址生长。
    pub(crate) fn top(&self) -> *mut u8 {
        // SAFETY: base + size 仍在同一次分配内（允许 one-past-end 指针）。
        unsafe { self.base.add(self.size) }
    }

    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// 栈底保护字节数：保护页时是页大小，红区兜底时是 `RED_ZONE_LEN`。
    pub(crate) fn guard_len(&self) -> usize {
        self.guard
    }

    /// 是否走"红区兜底"路径（没有 OS 保护页，必须靠软件检查兜底）。
    pub(crate) fn uses_red_zone(&self) -> bool {
        self.kind == AllocationKind::Heap
    }

    /// 栈指针是否还落在可用栈与红区之上。
    ///
    /// `sp` 是保存的栈指针（指向栈内当前帧），必须满足
    /// `base + guard < sp <= top`：低于 `base + guard` 说明已经写进红区/保护页。
    pub(crate) fn sp_within_bounds(&self, sp: *mut u8) -> bool {
        let sp_addr = sp as usize;
        let base_addr = self.base as usize;
        let top_addr = base_addr + self.size;
        // sp == base + guard 也视为越界：那是"还剩最后红区"的临界状态。
        sp_addr > base_addr + self.guard && sp_addr <= top_addr
    }

    /// 在栈底写入金丝雀（红区分配下用于事后确认底部未被写坏）。
    pub(crate) fn write_canary(&self) {
        // SAFETY: base 指向至少 CANARY_LEN 字节的可写内存。
        unsafe { ptr::write_bytes(self.base, CANARY_BYTE, CANARY_LEN) };
    }

    /// 栈底金丝雀是否完好；返回 false 说明栈被写到（或越过）了最底部。
    pub(crate) fn canary_intact(&self) -> bool {
        (0..CANARY_LEN).all(|index| {
            // SAFETY: index < CANARY_LEN，落在本块分配内。
            unsafe { *self.base.add(index) == CANARY_BYTE }
        })
    }

    /// 任务完成时回收栈：默认大小的保护页栈进入本线程缓存等待复用（S-03），
    /// 其余大小直接还给系统。重复调用是安全的空操作。
    pub(crate) fn reclaim(&mut self) {
        if self.allocation.is_null() {
            return;
        }
        if self.kind == AllocationKind::Guarded && self.size == DEFAULT_STACK_SIZE {
            let cached = std::mem::replace(
                self,
                Stack {
                    base: ptr::null_mut(),
                    size: 0,
                    allocation: ptr::null_mut(),
                    allocation_size: 0,
                    guard: 0,
                    kind: AllocationKind::Heap,
                },
            );
            recycle_cached_stack(cached);
            return;
        }
        self.release();
    }

    /// 提前释放栈（任务完成时由调度器回收）。重复调用是安全的空操作。
    pub(crate) fn release(&mut self) {
        if self.allocation.is_null() {
            return;
        }
        match self.kind {
            AllocationKind::Guarded => release_guarded(self.allocation, self.allocation_size),
            AllocationKind::Heap => {
                let layout = Layout::from_size_align(self.allocation_size, 16)
                    .expect("fiber stack layout is valid");
                // SAFETY: allocation 来自同一 layout 的 alloc，且只释放一次（随后置空）。
                unsafe { dealloc(self.allocation, layout) };
            }
        }
        self.allocation = ptr::null_mut();
        self.base = ptr::null_mut();
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        self.release();
    }
}

/// 在 `guard + size` 之前预留保护页的分配；平台/API 不支持时返回 `None`。
fn allocate_guarded(size: usize) -> Option<Stack> {
    if !guard_pages_enabled() {
        return None;
    }
    // 保护页必须整页对齐；可用栈也补齐到页边界，栈顶才能保持 16 字节对齐。
    let size = round_up(size, PAGE_SIZE);
    let guard = PAGE_SIZE;
    let total = guard.checked_add(size)?;
    let allocation = platform_allocate_guarded(total, guard)?;
    Some(Stack {
        // SAFETY: allocation 至少 total 字节，guard < total。
        base: unsafe { allocation.add(guard) },
        size,
        allocation,
        allocation_size: total,
        guard,
        kind: AllocationKind::Guarded,
    })
}

/// 普通堆分配：分配 `RED_ZONE_LEN + size`，前一段是红区，`base` 指向红区之后。
fn allocate_heap(size: usize) -> Stack {
    let guard = RED_ZONE_LEN;
    let total = guard + size;
    let layout = Layout::from_size_align(total, 16).expect("fiber stack layout is valid");
    // SAFETY: total >= MIN_STACK_SIZE + RED_ZONE_LEN，布局合法且非零。
    let allocation = unsafe { alloc(layout) };
    if allocation.is_null() {
        std::alloc::handle_alloc_error(layout);
    }
    // 红区填成金丝雀色：越界写在释放前就能被看出来。
    // SAFETY: allocation 至少 total 字节可写。
    unsafe { ptr::write_bytes(allocation, CANARY_BYTE, guard) };
    Stack {
        // SAFETY: allocation 至少 total 字节，guard < total。
        base: unsafe { allocation.add(guard) },
        size,
        allocation,
        allocation_size: total,
        guard,
        kind: AllocationKind::Heap,
    }
}

fn round_up(value: usize, align: usize) -> usize {
    (value + align - 1) & !(align - 1)
}

// ---------------------------------------------------------------------------
// 平台相关的保护页分配
// ---------------------------------------------------------------------------

/// 手写 kernel32 声明：ql-runtime 不额外依赖 `windows-sys`，避免把平台
/// crate 带进每个可执行产物的依赖图（S-02 只要求 fail-closed 保护页）。
#[cfg(windows)]
mod winapi {
    use std::ffi::c_void;

    pub const MEM_COMMIT: u32 = 0x0000_1000;
    pub const MEM_RESERVE: u32 = 0x0000_2000;
    pub const MEM_RELEASE: u32 = 0x0000_8000;
    pub const PAGE_READWRITE: u32 = 0x04;
    pub const PAGE_GUARD: u32 = 0x100;

    unsafe extern "system" {
        pub fn VirtualAlloc(
            address: *mut c_void,
            size: usize,
            allocation_type: u32,
            protect: u32,
        ) -> *mut c_void;
        pub fn VirtualProtect(
            address: *mut c_void,
            size: usize,
            new_protect: u32,
            old_protect: *mut u32,
        ) -> i32;
        pub fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
    }
}
#[cfg(windows)]
fn platform_allocate_guarded(total: usize, guard: usize) -> Option<*mut u8> {
    // SAFETY: 空地址 + 合法大小，交给 OS 选择基址。
    let allocation = unsafe {
        winapi::VirtualAlloc(
            std::ptr::null_mut(),
            total,
            winapi::MEM_RESERVE | winapi::MEM_COMMIT,
            winapi::PAGE_READWRITE,
        )
    };
    if allocation.is_null() {
        return None;
    }
    // 把最低一页标成 guard：读写它都会触发 STATUS_GUARD_PAGE_VIOLATION。
    let mut old = 0u32;
    // SAFETY: allocation 是本次 VirtualAlloc 的基址，guard 是其内一整页。
    let guarded = unsafe {
        winapi::VirtualProtect(
            allocation,
            guard,
            winapi::PAGE_READWRITE | winapi::PAGE_GUARD,
            &mut old,
        )
    };
    if guarded == 0 {
        // SAFETY: allocation 是本次 VirtualAlloc 的基址，释放整块。
        unsafe { winapi::VirtualFree(allocation, 0, winapi::MEM_RELEASE) };
        return None;
    }
    Some(allocation.cast::<u8>())
}

#[cfg(windows)]
fn release_guarded(allocation: *mut u8, _total: usize) {
    // MEM_RELEASE 要求 size == 0（整块释放）。
    // SAFETY: allocation 来自 platform_allocate_guarded 的 VirtualAlloc。
    unsafe {
        winapi::VirtualFree(
            allocation.cast::<std::ffi::c_void>(),
            0,
            winapi::MEM_RELEASE,
        )
    };
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn platform_allocate_guarded(total: usize, guard: usize) -> Option<*mut u8> {
    mod libc_shim {
        use std::ffi::c_void;

        pub const PROT_NONE: i32 = 0;
        pub const PROT_READ: i32 = 1;
        pub const PROT_WRITE: i32 = 2;
        pub const MAP_PRIVATE: i32 = 0x02;
        pub const MAP_ANONYMOUS: i32 = 0x20;
        pub const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;

        unsafe extern "C" {
            pub fn mmap(
                address: *mut c_void,
                length: usize,
                prot: i32,
                flags: i32,
                fd: i32,
                offset: i64,
            ) -> *mut c_void;
            pub fn mprotect(address: *mut c_void, length: usize, prot: i32) -> i32;
            pub fn munmap(address: *mut c_void, length: usize) -> i32;
        }
    }

    // SAFETY: 匿名私有映射，长度页对齐。
    let allocation = unsafe {
        libc_shim::mmap(
            std::ptr::null_mut(),
            total,
            libc_shim::PROT_READ | libc_shim::PROT_WRITE,
            libc_shim::MAP_PRIVATE | libc_shim::MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if allocation == libc_shim::MAP_FAILED {
        return None;
    }
    // SAFETY: allocation 起点的第一页属于本次映射，改成不可访问即保护页。
    let protected = unsafe { libc_shim::mprotect(allocation, guard, libc_shim::PROT_NONE) };
    if protected != 0 {
        // SAFETY: allocation 是本次 mmap 的返回值，长度 total。
        unsafe { libc_shim::munmap(allocation, total) };
        return None;
    }
    Some(allocation.cast::<u8>())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn release_guarded(allocation: *mut u8, total: usize) {
    mod libc_shim {
        use std::ffi::c_void;
        unsafe extern "C" {
            pub fn munmap(address: *mut c_void, length: usize) -> i32;
        }
    }
    // SAFETY: allocation 来自同文件的 mmap，长度一致。
    unsafe { libc_shim::munmap(allocation.cast::<c_void>(), total) };
}

/// 其他平台：没有便宜的保护页实现，退回红区 + 金丝雀（S-02 允许）。
#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
fn platform_allocate_guarded(_total: usize, _guard: usize) -> Option<*mut u8> {
    None
}

#[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
fn release_guarded(_allocation: *mut u8, _total: usize) {
    unreachable!("guarded stacks are never allocated on this platform")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_stack_is_sixteen_kib_and_sixteen_byte_aligned() {
        let stack = Stack::allocate(0);
        assert_eq!(stack.size(), 16 * 1024);
        assert_eq!(stack.top() as usize % 16, 0);
        assert!(stack.canary_intact());
    }

    #[test]
    fn tiny_stack_request_is_raised_to_the_minimum() {
        let stack = Stack::allocate(64);
        assert_eq!(stack.size(), MIN_STACK_SIZE);
    }

    #[test]
    fn canary_detects_a_write_at_the_stack_base() {
        let stack = Stack::allocate(0);
        // SAFETY: 模拟越界写底部一个字节，正是金丝雀要发现的情形。
        unsafe { *stack.base = CANARY_BYTE.wrapping_add(1) };
        assert!(!stack.canary_intact());
    }

    #[test]
    fn release_is_idempotent() {
        let mut stack = Stack::allocate(0);
        stack.release();
        stack.release();
        assert!(stack.base.is_null());
    }

    #[test]
    fn guard_is_at_least_a_page_and_base_sits_above_it() {
        let stack = Stack::allocate(0);
        // 两种分配方式都必须预留栈底保护（保护页或红区）。
        assert!(stack.guard_len() >= PAGE_SIZE || stack.guard_len() == RED_ZONE_LEN);
        assert_eq!(
            stack.base as usize,
            stack.allocation as usize + stack.guard_len()
        );
        // 栈顶 = 可用栈最高地址，且与 base 相差 size。
        assert_eq!(stack.top() as usize, stack.base as usize + stack.size());
    }

    #[test]
    fn sp_bounds_reject_red_zone_and_accept_top_of_stack() {
        let stack = Stack::allocate(0);
        let base = stack.base as usize;
        let guard = stack.guard_len();
        // 正常帧：栈内任何位置都合法。
        // SAFETY: base + guard + 512 落在本块分配内。
        assert!(stack.sp_within_bounds((base + guard + 512) as *mut u8));
        assert!(stack.sp_within_bounds(stack.top()));
        // 红区/保护页边界与以外都非法。
        assert!(!stack.sp_within_bounds((base + guard) as *mut u8));
        assert!(!stack.sp_within_bounds((base + guard - 1) as *mut u8));
        assert!(!stack.sp_within_bounds(stack.top().wrapping_add(1)));
    }
}
