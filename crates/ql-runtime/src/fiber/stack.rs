//! fiber 栈的堆分配与溢出检测（金丝雀）。
//!
//! S0 用 `std` 堆内存模拟栈：固定大小、16 字节对齐。真正的保护页 / mmap
//! 留给后续移植。金丝雀只能发现"栈被用到最底部 16 字节"的越界，无法在溢出
//! 的瞬间拦截——这是 S0 已知限制，见 `crates/ql-runtime/task.md`。

use std::alloc::{Layout, alloc, dealloc};
use std::ptr;

/// 默认 fiber 栈大小：16 KiB（与 task-131 规格一致）。
pub(crate) const DEFAULT_STACK_SIZE: usize = 16 * 1024;
/// 允许的最小栈：再小连启动帧都放不下。
pub(crate) const MIN_STACK_SIZE: usize = 4 * 1024;

/// 栈底金丝雀长度与填充字节。
const CANARY_LEN: usize = 16;
const CANARY_BYTE: u8 = 0xA5;

/// 一块固定大小的 fiber 栈。
pub(crate) struct Stack {
    base: *mut u8,
    size: usize,
}

impl Stack {
    /// 分配一块栈：`requested == 0` 用默认大小，过小请求会被抬到最小大小，
    /// 并按 16 字节向上取整。
    pub(crate) fn allocate(requested: usize) -> Self {
        let size = if requested == 0 {
            DEFAULT_STACK_SIZE
        } else {
            requested.max(MIN_STACK_SIZE)
        };
        let size = (size + 15) & !15;
        let layout = Layout::from_size_align(size, 16).expect("fiber stack layout is valid");
        // SAFETY: size >= MIN_STACK_SIZE，布局合法且非零。
        let base = unsafe { alloc(layout) };
        if base.is_null() {
            std::alloc::handle_alloc_error(layout);
        }
        let stack = Self { base, size };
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

    /// 在栈底写入金丝雀。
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

    /// 提前释放栈（任务完成时由调度器回收）。重复调用是安全的空操作。
    pub(crate) fn release(&mut self) {
        if self.base.is_null() {
            return;
        }
        let layout = Layout::from_size_align(self.size, 16).expect("fiber stack layout is valid");
        // SAFETY: base 来自同一 layout 的 alloc，且只释放一次（随后 base 置空）。
        unsafe { dealloc(self.base, layout) };
        self.base = ptr::null_mut();
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        self.release();
    }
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
}
