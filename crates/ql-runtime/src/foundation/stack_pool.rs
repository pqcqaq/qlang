//! 裸机静态 fiber 栈池（S5.1 / concurrency.md §9 B-02）。
//!
//! 没有 OS 保护页可用，所以"栈溢出"必须由软件给出确定性诊断：
//!
//! - 栈槽在静态数组里，**容量固定**；`acquire` 拿不到槽位时返回 `None`，
//!   调用方 fail-closed（trap），绝不偷偷扩大池子；
//! - 每个槽底部（低地址端）有 16 字节金丝雀 `0xA5`。Cortex-M 栈向下增长，
//!   溢出最先踩到的就是槽底，因此"释放/任务结束前检查金丝雀"能发现绝大多数溢出；
//! - 槽体按 16 字节对齐（`#[repr(align(16))]`），栈顶也按 16 字节对齐，
//!   满足 AAPCS 对 8 字节对齐的要求并给 S5.2 的固定启动帧留出余地。
//!
//! 池本身**不做同步**：调用方必须在临界区（裸机上是 `PRIMASK` 关中断）里使用它，
//! 这与 S0 的协作式 M:1 模型一致 —— 只有中断会抢占，而 S5.1 还没有启用中断里的
//! 调度入口（S5.2 才放开 ISR `go`，且届时同样走临界区）。

/// 栈槽对齐粒度。
pub(crate) const STACK_ALIGN: usize = 16;
/// 金丝雀长度（字节）。
pub(crate) const CANARY_LEN: usize = 16;
/// 金丝雀填充字节。
pub(crate) const CANARY_BYTE: u8 = 0xA5;
/// 一个栈槽的最小可用字节数：足够跑陷阱格式化与最小 thunk。
pub(crate) const MIN_SLOT_BYTES: usize = 512;

/// 一个 16 字节对齐的静态栈槽。
#[repr(align(16))]
#[derive(Clone, Copy)]
struct StackSlot<const BYTES: usize> {
    bytes: [u8; BYTES],
}

/// 栈槽句柄（就是池内下标）。句柄只在本池内有效。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StackHandle {
    index: u16,
}

impl StackHandle {
    /// 池内下标，供任务记录保存以便之后归还。
    pub(crate) const fn index(self) -> u16 {
        self.index
    }
}

/// 栈池操作错误。全部是调用方违约或真实溢出，调用方应当 trap。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StackPoolError {
    /// 下标越界。
    IndexOutOfRange,
    /// 该槽当前未被占用（重复释放）。
    SlotNotInUse,
    /// 金丝雀被写坏：发生了栈溢出，栈内容已不可信。
    CanaryOverwritten,
}

/// 固定槽数、固定槽大小的静态栈池。
pub(crate) struct StackPool<const SLOT_BYTES: usize, const SLOTS: usize> {
    slots: [StackSlot<SLOT_BYTES>; SLOTS],
    in_use: [bool; SLOTS],
    used: usize,
}

impl<const SLOT_BYTES: usize, const SLOTS: usize> StackPool<SLOT_BYTES, SLOTS> {
    /// 建一个全空闲的栈池。容量约束在编译期检查。
    pub(crate) const fn new() -> Self {
        assert!(
            SLOT_BYTES.is_multiple_of(STACK_ALIGN),
            "栈槽大小必须是 16 的倍数"
        );
        assert!(SLOT_BYTES >= MIN_SLOT_BYTES, "栈槽至少要有 512 字节");
        assert!(SLOTS >= 1, "栈池至少要有 1 个槽");
        Self {
            slots: [StackSlot {
                bytes: [0; SLOT_BYTES],
            }; SLOTS],
            in_use: [false; SLOTS],
            used: 0,
        }
    }

    /// 槽位总数。
    pub(crate) const fn capacity(&self) -> usize {
        SLOTS
    }

    /// 单槽字节数。
    pub(crate) const fn slot_bytes(&self) -> usize {
        SLOT_BYTES
    }

    /// 已占用槽数。
    pub(crate) const fn used(&self) -> usize {
        self.used
    }

    /// 空闲槽数。
    pub(crate) const fn free(&self) -> usize {
        SLOTS - self.used
    }

    /// 申请一个栈槽：清零金丝雀后返回句柄；池满返回 `None`（不扩容）。
    pub(crate) fn acquire(&mut self) -> Option<StackHandle> {
        let mut index = 0;
        while index < SLOTS {
            if !self.in_use[index] {
                self.in_use[index] = true;
                self.used += 1;
                self.reset_canary(index);
                return Some(StackHandle {
                    index: index as u16,
                });
            }
            index += 1;
        }
        None
    }

    /// 归还栈槽。先检查金丝雀，写坏了就返回错误（调用方 trap）。
    ///
    /// 注意：即便金丝雀已损坏，这里也会把槽标回空闲 —— 错误路径紧接着就是
    /// 不可恢复的 trap，泄漏一个槽没有意义；保留"归还"语义是为了让单测能
    /// 观察错误码而不留下无法复位的池状态。
    pub(crate) fn release(&mut self, handle: StackHandle) -> Result<(), StackPoolError> {
        let index = handle.index as usize;
        if index >= SLOTS {
            return Err(StackPoolError::IndexOutOfRange);
        }
        if !self.in_use[index] {
            return Err(StackPoolError::SlotNotInUse);
        }
        let intact = self.canary_intact_at(index);
        self.in_use[index] = false;
        self.used -= 1;
        if !intact {
            return Err(StackPoolError::CanaryOverwritten);
        }
        Ok(())
    }

    /// 按池内下标归还（任务记录里只存下标）。
    pub(crate) fn release_index(&mut self, index: u16) -> Result<(), StackPoolError> {
        self.release(StackHandle { index })
    }

    /// 检查金丝雀是否完好；句柄非法时返回错误。
    pub(crate) fn canary_intact(&self, handle: StackHandle) -> Result<bool, StackPoolError> {
        let index = handle.index as usize;
        if index >= SLOTS {
            return Err(StackPoolError::IndexOutOfRange);
        }
        if !self.in_use[index] {
            return Err(StackPoolError::SlotNotInUse);
        }
        Ok(self.canary_intact_at(index))
    }

    /// 槽底（最低地址，金丝雀所在处）指针。
    pub(crate) fn base(&mut self, handle: StackHandle) -> *mut u8 {
        self.slots[handle.index as usize].bytes.as_mut_ptr()
    }

    /// 槽顶（最高地址之后）指针；因为槽大小是 16 的倍数且槽本身 16 对齐，
    /// 该指针同样 16 字节对齐。
    pub(crate) fn end(&mut self, handle: StackHandle) -> *mut u8 {
        let slot = &mut self.slots[handle.index as usize].bytes;
        // SAFETY: 槽大小 SLOT_BYTES 是数组真实长度，end 恰好指向尾后一格，
        // 不越界（只用于计算初始 SP，不解引用）。
        unsafe { slot.as_mut_ptr().add(SLOT_BYTES) }
    }

    /// `sp` 是否落在该槽的 `[base, end)` 区间内。
    pub(crate) fn sp_within_bounds(&mut self, handle: StackHandle, sp: usize) -> bool {
        let base = self.base(handle) as usize;
        let end = self.end(handle) as usize;
        (base..end).contains(&sp)
    }

    fn reset_canary(&mut self, index: usize) {
        let slot = &mut self.slots[index].bytes;
        for byte in &mut slot[..CANARY_LEN] {
            *byte = CANARY_BYTE;
        }
    }

    fn canary_intact_at(&self, index: usize) -> bool {
        self.slots[index].bytes[..CANARY_LEN]
            .iter()
            .all(|byte| *byte == CANARY_BYTE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acquires_distinct_aligned_slots() {
        let mut pool = StackPool::<1024, 3>::new();
        let first = pool.acquire().unwrap();
        let second = pool.acquire().unwrap();
        assert_ne!(first.index(), second.index());
        assert_eq!(pool.used(), 2);
        assert_eq!(pool.free(), 1);
        let base = pool.base(first) as usize;
        let end = pool.end(first) as usize;
        assert_eq!(base % STACK_ALIGN, 0);
        assert_eq!(end - base, 1024);
        assert_eq!(end % STACK_ALIGN, 0);
        assert!(pool.sp_within_bounds(first, base));
        assert!(!pool.sp_within_bounds(first, end));
    }

    #[test]
    fn pool_exhaustion_is_fail_closed() {
        let mut pool = StackPool::<512, 2>::new();
        assert!(pool.acquire().is_some());
        assert!(pool.acquire().is_some());
        assert!(pool.acquire().is_none());
        assert_eq!(pool.free(), 0);
    }

    #[test]
    fn release_enables_reuse_and_checks_canary() {
        let mut pool = StackPool::<512, 1>::new();
        let handle = pool.acquire().unwrap();
        // 正常归还后可以再次申请。
        assert_eq!(pool.release(handle), Ok(()));
        assert!(pool.acquire().is_some());
        assert_eq!(pool.used(), 1);
        // 重复释放同一句柄是调用方错误。
        assert_eq!(pool.release(handle), Ok(()));
        assert_eq!(pool.release(handle), Err(StackPoolError::SlotNotInUse));
    }

    #[test]
    fn canary_overwrite_is_reported() {
        let mut pool = StackPool::<512, 1>::new();
        let handle = pool.acquire().unwrap();
        assert_eq!(pool.canary_intact(handle), Ok(true));
        // 模拟向下增长越过栈底：写坏槽的最底部若干字节。
        let base = pool.base(handle);
        // SAFETY: base 指向该槽有效内存，只写金丝雀范围内。
        unsafe { base.write_bytes(0x00, CANARY_LEN) };
        assert_eq!(pool.canary_intact(handle), Ok(false));
        assert_eq!(pool.release(handle), Err(StackPoolError::CanaryOverwritten));
    }

    #[test]
    fn out_of_range_handle_is_rejected() {
        let mut pool = StackPool::<512, 1>::new();
        let bogus = StackHandle { index: 7 };
        assert_eq!(pool.release(bogus), Err(StackPoolError::IndexOutOfRange));
        assert_eq!(
            pool.canary_intact(bogus),
            Err(StackPoolError::IndexOutOfRange)
        );
    }
}
