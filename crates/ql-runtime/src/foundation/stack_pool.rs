//! 裸机静态 fiber 栈池（S5.1 / concurrency.md §9 B-02，S5.2 补水位与栈段）。
//!
//! 没有 OS 保护页可用，所以"栈溢出"必须由软件给出确定性诊断：
//!
//! - 栈内存由调用方给的一块**静态 arena** 提供（S5.2 起是
//!   `fiber::bare::ql_stacks` 里 `#[link_section = ".ql_stacks"]` 的静态数组，
//!   由 `platform/bare/link.ld` 圈进独立段，便于 MPU 后续把整段设成只读/守卫）；
//!   池只保存指针与占用位图，**容量构建期固定**，`acquire` 拿不到槽位时返回
//!   `None`，调用方 fail-closed（trap），绝不偷偷扩大池子；
//! - 每个槽底部（低地址端）有 16 字节金丝雀 `0xA5`。Cortex-M 栈向下增长，
//!   溢出最先踩到的就是槽底，因此"释放/任务结束前检查金丝雀"能发现绝大多数溢出；
//! - 槽体按 16 字节对齐（arena 16 对齐 + 槽大小 16 的倍数），栈顶也按 16 字节
//!   对齐，满足 AAPCS 与 PendSV 异常帧的对齐要求；
//! - **水位**：每次切换前把当前 SP 采样交给 [`StackPool::observe_sp`]，池记录每个
//!   槽观察到的最深使用量。金丝雀是"已经溢出"的兜底，水位是"快溢出"的早期
//!   信号（诊断/MPU 阈值都可以读它），二者互补。
//! - **守卫带（S5.3b）**：`GUARD_BYTES > 0` 时每个槽前面留一段纯填充（默认由
//!   `fiber::bare::ql_stacks` 传入 256 字节），裸机 MPU 把它设成 no-access，
//!   于是"不经过 SP 的野写"在**写入那一拍**就触发 MemManage，而不是等到释放时
//!   才看金丝雀。守卫带不属于任何槽，句柄只能看到 `[base, end)`；槽与槽之间
//!   按 32 字节对齐（MPU region 对齐要求），槽大小不是 32 的倍数时差额归入
//!   填充。宿主构建默认 `GUARD_BYTES = 0`，布局与 S5.2 逐字节一致。
//!
//! 池本身**不做同步**：调用方必须在临界区里使用它。S5.2 起该临界区是可重入的
//! （[`crate::foundation::critical`]），且中断入口只允许 `wake`，不会并发改池。

/// 栈槽对齐粒度。
pub(crate) const STACK_ALIGN: usize = 16;
/// 金丝雀长度（字节）。
pub(crate) const CANARY_LEN: usize = 16;
/// 金丝雀填充字节。
pub(crate) const CANARY_BYTE: u8 = 0xA5;
/// 一个栈槽的最小可用字节数：足够跑陷阱格式化与最小 thunk。
pub(crate) const MIN_SLOT_BYTES: usize = 512;

/// 守卫带的最小字节数（Cortex-M MPU region 的最小粒度）。
pub(crate) const MIN_GUARD_BYTES: usize = 32;

/// 槽间距：`GUARD_BYTES == 0` 时就是槽大小（宿主布局不变）；否则按 32 字节
/// 向上下取整（守卫带必须 32 字节对齐才能编程成一个 MPU region）。
pub(crate) const fn stride_for(slot_bytes: usize, guard_bytes: usize) -> usize {
    if guard_bytes == 0 {
        slot_bytes
    } else {
        (slot_bytes + guard_bytes + (MIN_GUARD_BYTES - 1)) & !(MIN_GUARD_BYTES - 1)
    }
}

/// 整个 arena 需要的字节数（含守卫带与对齐填充）。
pub(crate) const fn arena_bytes_for(slots: usize, slot_bytes: usize, guard_bytes: usize) -> usize {
    slots * stride_for(slot_bytes, guard_bytes)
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

    /// 从任务记录里保存的槽下标重建句柄（切换路径采样水位、回收延迟栈用）。
    ///
    /// 不校验下标范围：真正使用时会经过 [`StackPool::observe_sp`] /
    /// [`StackPool::release`] 的范围检查，越界会得到 `IndexOutOfRange` 而不是
    /// 越界访问。
    pub(crate) const fn from_index(index: u16) -> Self {
        Self { index }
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
    /// 切换采样到的 SP 已经离开该槽的可用区间：正在/已经溢出。
    StackOverflow {
        /// 越界的 SP（用于诊断定位）。
        sp: usize,
    },
}

impl core::fmt::Display for StackPoolError {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::IndexOutOfRange => {
                write!(
                    formatter,
                    "bare-metal stack pool: stack slot index out of range"
                )
            }
            Self::SlotNotInUse => {
                write!(
                    formatter,
                    "bare-metal stack pool: stack slot was already released"
                )
            }
            Self::CanaryOverwritten => write!(
                formatter,
                "bare-metal stack overflow: the canary at the bottom of a fiber stack was \
                 overwritten, so the fiber ran past its stack slot"
            ),
            Self::StackOverflow { sp } => write!(
                formatter,
                "bare-metal stack overflow: sampled stack pointer 0x{sp:08x} left its own \
                 stack slot while switching fibers"
            ),
        }
    }
}

/// 固定槽数、固定槽大小的静态栈池；栈内存来自外部 arena。
///
/// `GUARD_BYTES` 是每个槽前方的守卫带长度（0 = 关闭，S5.2 的紧凑布局）。
/// 守卫带是纯填充：池从不读写它，裸机后端可以把它们编程成 no-access MPU region。
pub(crate) struct StackPool<const SLOT_BYTES: usize, const SLOTS: usize, const GUARD_BYTES: usize = 0> {
    /// 槽 0 的守卫带起点；槽 `index` 的基址 =
    /// `arena + index * stride_for(SLOT_BYTES, GUARD_BYTES) + GUARD_BYTES`。
    arena: *mut u8,
    in_use: [bool; SLOTS],
    used: usize,
    /// 每个槽观察到的最深使用量（字节，自槽顶向下）。
    peak_usage: [usize; SLOTS],
}

impl<const SLOT_BYTES: usize, const SLOTS: usize, const GUARD_BYTES: usize>
    StackPool<SLOT_BYTES, SLOTS, GUARD_BYTES>
{
    /// 用一块静态 arena 建一个全空闲的栈池。容量与对齐约束在编译期检查。
    ///
    /// `arena` 必须指向 `arena_bytes_for(SLOTS, SLOT_BYTES, GUARD_BYTES)` 字节、
    /// 32 字节对齐的可写内存，并且活得比池长（裸机上它就是 `static`）。
    pub(crate) const fn new(arena: *mut u8) -> Self {
        assert!(
            SLOT_BYTES.is_multiple_of(STACK_ALIGN),
            "栈槽大小必须是 16 的倍数"
        );
        assert!(SLOT_BYTES >= MIN_SLOT_BYTES, "栈槽至少要有 512 字节");
        assert!(SLOTS >= 1, "栈池至少要有 1 个槽");
        assert!(
            GUARD_BYTES == 0
                || (GUARD_BYTES >= MIN_GUARD_BYTES && GUARD_BYTES.is_power_of_two()),
            "守卫带必须是 2 的幂且不小于 32 字节（MPU region 粒度）"
        );
        assert!(
            GUARD_BYTES == 0 || stride_for(SLOT_BYTES, GUARD_BYTES).is_multiple_of(MIN_GUARD_BYTES),
            "带守卫带的槽间距必须是 32 的倍数"
        );
        // 指针值不能在 const 求值里转成整数比较，所以"非空 / 对齐"放到首次
        // acquire 的 debug 断言里；生产路径由 arena 的类型保证（裸机上它是
        // `#[repr(align(32))]` 的 `StackArena`）。
        Self {
            arena,
            in_use: [false; SLOTS],
            used: 0,
            peak_usage: [0; SLOTS],
        }
    }

    /// 槽间距（基址之差）：`SLOT_BYTES + GUARD_BYTES` 按 32 字节对齐。
    #[allow(dead_code)] // 裸机后端起 MPU region 时读它；宿主只靠布局不变。
    pub(crate) const fn stride(&self) -> usize {
        stride_for(SLOT_BYTES, GUARD_BYTES)
    }

    /// 守卫带长度（0 表示与 S5.2 相同的紧凑布局）。
    #[allow(dead_code)] // 裸机后端起 MPU region 时读它。
    pub(crate) const fn guard_bytes(&self) -> usize {
        GUARD_BYTES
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

    /// 申请一个栈槽：清零金丝雀与水位后返回句柄；池满返回 `None`（不扩容）。
    pub(crate) fn acquire(&mut self) -> Option<StackHandle> {
        // 运行期再校验一次 arena（const 构造里做不到指针→整数转换）。
        debug_assert!(self.arena as usize != 0, "栈池 arena 不能是空指针");
        debug_assert!(
            (self.arena as usize).is_multiple_of(STACK_ALIGN),
            "栈池 arena 必须 16 字节对齐"
        );
        debug_assert!(
            GUARD_BYTES == 0 || (self.arena as usize).is_multiple_of(MIN_GUARD_BYTES),
            "带守卫带的栈池 arena 必须 32 字节对齐"
        );
        let mut index = 0;
        while index < SLOTS {
            if !self.in_use[index] {
                self.in_use[index] = true;
                self.used += 1;
                self.peak_usage[index] = 0;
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
        let index = self.checked_index(handle)?;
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
        let index = self.checked_index(handle)?;
        if !self.in_use[index] {
            return Err(StackPoolError::SlotNotInUse);
        }
        Ok(self.canary_intact_at(index))
    }

    /// 槽底（最低地址，金丝雀所在处）指针；守卫带在它下方。
    pub(crate) fn base(&self, handle: StackHandle) -> *mut u8 {
        // SAFETY: 调用方保证句柄来自本池（`release`/`checked_index` 会做完整校验）。
        self.slot_base_at(handle.index as usize)
    }

    /// 槽顶（最高地址之后）指针；因为 arena、槽大小与守卫带都按 16/32 对齐，该
    /// 指针同样 16 字节对齐（异常返回要求 SP 8 字节对齐，16 对齐是更强的保证）。
    pub(crate) fn end(&self, handle: StackHandle) -> *mut u8 {
        // SAFETY: 槽区间由 arena 容量保证在 `stride * SLOTS` 之内。
        unsafe { self.base(handle).add(SLOT_BYTES) }
    }

    /// 守卫带起点（槽 `index` 的 `base - GUARD_BYTES`）；裸机后端起 MPU 用。
    #[allow(dead_code)] // 仅裸机后端的 MPU 初始化读它。
    pub(crate) fn guard_base(&self, index: usize) -> *mut u8 {
        // SAFETY: 守卫带在 arena 内（下标由 MPU 侧按 SLOTS 检查）。
        unsafe { self.arena.add(index * stride_for(SLOT_BYTES, GUARD_BYTES)) }
    }

    /// `sp` 是否落在该槽的 `[base, end)` 区间内。
    pub(crate) fn sp_within_bounds(&self, handle: StackHandle, sp: usize) -> bool {
        let base = self.base(handle) as usize;
        let end = self.end(handle) as usize;
        (base..end).contains(&sp)
    }

    /// 记录一次切换前采样的 SP，返回该槽截至目前的**最深使用量**（字节）。
    ///
    /// 采样点必须已经离开金丝雀区（`base + CANARY_LEN`）且不高于槽顶；否则说明
    /// 栈已经溢出到自己的哨兵/池外，返回 [`StackPoolError::StackOverflow`]，
    /// 由调用方 trap。行为与金丝雀互补：金丝雀在**释放时**才发现硬溢出，水位
    /// 在**每次切换**时就能发现"踩线"。
    pub(crate) fn observe_sp(
        &mut self,
        handle: StackHandle,
        sp: usize,
    ) -> Result<usize, StackPoolError> {
        let index = self.checked_index(handle)?;
        if !self.in_use[index] {
            return Err(StackPoolError::SlotNotInUse);
        }
        let base = self.base(handle) as usize;
        let end = self.end(handle) as usize;
        // 可用区间 = [base + CANARY_LEN, end]；SP 可以恰好等于 end（刚起栈时
        // 赋值给 SP 的"尾后"值），再往上就是别人的内存。
        let usable_floor = base + CANARY_LEN;
        if sp < usable_floor || sp > end {
            return Err(StackPoolError::StackOverflow { sp });
        }
        let usage = end - sp;
        if usage > self.peak_usage[index] {
            self.peak_usage[index] = usage;
        }
        Ok(usage)
    }

    /// 该槽截至目前的峰值使用量（字节）；句柄非法时返回错误。
    ///
    /// 每次 `acquire` 会把它清零，因此它描述"本次占用以来"的最深水位。
    pub(crate) fn peak_usage(&self, handle: StackHandle) -> Result<usize, StackPoolError> {
        let index = self.checked_index(handle)?;
        if !self.in_use[index] {
            return Err(StackPoolError::SlotNotInUse);
        }
        Ok(self.peak_usage[index])
    }

    /// 句柄 → 池内下标；越界返回错误（不做 panic，调用方统一走 trap 路径）。
    fn checked_index(&self, handle: StackHandle) -> Result<usize, StackPoolError> {
        let index = handle.index as usize;
        if index >= SLOTS {
            return Err(StackPoolError::IndexOutOfRange);
        }
        Ok(index)
    }

    fn slot_base_at(&self, index: usize) -> *mut u8 {
        // SAFETY: 槽区间由 arena 容量保证在 `stride * SLOTS` 之内；调用方传入的
        // 下标已经过 `checked_index` 或来自 `acquire` 的空位扫描。
        unsafe {
            self.arena
                .add(index * stride_for(SLOT_BYTES, GUARD_BYTES) + GUARD_BYTES)
        }
    }

    fn reset_canary(&mut self, index: usize) {
        let base = self.slot_base_at(index);
        // SAFETY: 槽底 16 字节属于 arena。
        unsafe { core::ptr::write_bytes(base, CANARY_BYTE, CANARY_LEN) };
    }

    fn canary_intact_at(&self, index: usize) -> bool {
        let base = self.slot_base_at(index);
        // SAFETY: 槽底 16 字节属于 arena。
        (0..CANARY_LEN).all(|offset| unsafe { base.add(offset).read() } == CANARY_BYTE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 字节对齐的测试 arena：模拟 `ql_stacks` 里那块静态内存。
    #[repr(align(16))]
    struct TestArena<const BYTES: usize>([u8; BYTES]);

    impl<const BYTES: usize> TestArena<BYTES> {
        const fn new() -> Self {
            Self([0; BYTES])
        }

        fn base(&mut self) -> *mut u8 {
            self.0.as_mut_ptr()
        }
    }

    #[test]
    fn acquires_distinct_aligned_slots() {
        let mut arena = TestArena::<{ 1024 * 3 }>::new();
        let mut pool = StackPool::<1024, 3>::new(arena.base());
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
        let mut arena = TestArena::<{ 512 * 2 }>::new();
        let mut pool = StackPool::<512, 2>::new(arena.base());
        assert!(pool.acquire().is_some());
        assert!(pool.acquire().is_some());
        assert!(pool.acquire().is_none());
        assert_eq!(pool.free(), 0);
    }

    #[test]
    fn release_enables_reuse_and_checks_canary() {
        let mut arena = TestArena::<512>::new();
        let mut pool = StackPool::<512, 1>::new(arena.base());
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
        let mut arena = TestArena::<512>::new();
        let mut pool = StackPool::<512, 1>::new(arena.base());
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
        let mut arena = TestArena::<512>::new();
        let mut pool = StackPool::<512, 1>::new(arena.base());
        let bogus = StackHandle { index: 7 };
        assert_eq!(pool.release(bogus), Err(StackPoolError::IndexOutOfRange));
        assert_eq!(
            pool.canary_intact(bogus),
            Err(StackPoolError::IndexOutOfRange)
        );
        assert_eq!(pool.peak_usage(bogus), Err(StackPoolError::IndexOutOfRange));
    }

    #[test]
    fn water_level_tracks_deepest_sp_and_ignores_shallower_samples() {
        let mut arena = TestArena::<1024>::new();
        let mut pool = StackPool::<1024, 1>::new(arena.base());
        let handle = pool.acquire().unwrap();
        let end = pool.end(handle) as usize;
        // 刚起栈：SP 在槽顶，使用量 0（这次采样也算一次"最深"）。
        assert_eq!(pool.observe_sp(handle, end), Ok(0));
        assert_eq!(pool.peak_usage(handle), Ok(0));
        // 往下用 256 字节：水位变 256。
        assert_eq!(pool.observe_sp(handle, end - 256), Ok(256));
        assert_eq!(pool.peak_usage(handle), Ok(256));
        // 之后回到浅处不降低水位（峰值语义）。
        assert_eq!(pool.observe_sp(handle, end - 64), Ok(64));
        assert_eq!(pool.peak_usage(handle), Ok(256));
        // 更深一次：水位继续涨。
        assert_eq!(pool.observe_sp(handle, end - 400), Ok(400));
        assert_eq!(pool.peak_usage(handle), Ok(400));
    }

    #[test]
    fn sp_overflow_is_reported_before_canary_check() {
        let mut arena = TestArena::<512>::new();
        let mut pool = StackPool::<512, 1>::new(arena.base());
        let handle = pool.acquire().unwrap();
        let base = pool.base(handle) as usize;
        let end = pool.end(handle) as usize;
        // 踩进金丝雀区：立即报 StackOverflow（不必等释放时的金丝雀检查）。
        let inside_canary = base + CANARY_LEN - 4;
        assert_eq!(
            pool.observe_sp(handle, inside_canary),
            Err(StackPoolError::StackOverflow { sp: inside_canary })
        );
        // 越过槽顶（SP 高于 end）同样不可接受。
        let outside = end + 8;
        assert_eq!(
            pool.observe_sp(handle, outside),
            Err(StackPoolError::StackOverflow { sp: outside })
        );
        // 恰好等于 end 是合法的"刚起栈"值。
        assert_eq!(pool.observe_sp(handle, end), Ok(0));
    }

    #[test]
    fn acquire_resets_water_level_and_canary() {
        let mut arena = TestArena::<512>::new();
        let mut pool = StackPool::<512, 1>::new(arena.base());
        let handle = pool.acquire().unwrap();
        let end = pool.end(handle) as usize;
        assert_eq!(pool.observe_sp(handle, end - 300), Ok(300));
        assert_eq!(pool.release(handle), Ok(()));
        let handle = pool.acquire().unwrap();
        // 新一轮占用从 0 开始计水位；金丝雀也被重新填充。
        assert_eq!(pool.peak_usage(handle), Ok(0));
        assert_eq!(pool.canary_intact(handle), Ok(true));
    }

    // ---- S5.3b 守卫带布局（宿主上只验证几何，MPU 编程在裸机后端） ----

    /// 32 字节对齐的测试 arena：带守卫带的池要求 MPU region 粒度对齐。
    #[repr(align(32))]
    struct GuardArena<const BYTES: usize>([u8; BYTES]);

    impl<const BYTES: usize> GuardArena<BYTES> {
        const fn new() -> Self {
            Self([0; BYTES])
        }

        fn base(&mut self) -> *mut u8 {
            self.0.as_mut_ptr()
        }

        fn bytes(&self) -> &[u8] {
            &self.0
        }
    }

    #[test]
    fn guard_bands_pad_slots_and_never_alias_them() {
        // 512 + 64 = 576（32 的倍数）：槽 0 的守卫带 = arena[0..64]，
        // 槽 0 = arena[64..576]，槽 1 的守卫带 = arena[576..640]。
        let mut arena = GuardArena::<{ arena_bytes_for(2, 512, 64) }>::new();
        let mut pool = StackPool::<512, 2, 64>::new(arena.base());
        assert_eq!(arena_bytes_for(2, 512, 64), 1152);
        assert_eq!(pool.stride(), 576);
        assert_eq!(pool.guard_bytes(), 64);

        let first = pool.acquire().unwrap();
        let second = pool.acquire().unwrap();
        let arena_base = arena.base() as usize;
        assert_eq!(pool.base(first) as usize, arena_base + 64);
        assert_eq!(pool.end(first) as usize, arena_base + 576);
        assert_eq!(pool.base(second) as usize, arena_base + 640);
        assert_eq!(pool.end(second) as usize, arena_base + 1152);
        // 守卫带起点就是该槽区间在 arena 里的偏移。
        assert_eq!(pool.guard_base(0) as usize, arena_base);
        assert_eq!(pool.guard_base(1) as usize, arena_base + 576);
        // 槽顶满足异常返回的 16 字节对齐。
        assert_eq!(pool.end(first) as usize % STACK_ALIGN, 0);

        // 金丝雀写在槽底而不是守卫带里：守卫带保持全 0（裸机 MPU 会把它设成
        // no-access，池自己绝不能碰）。
        let guard = &arena.bytes()[0..64];
        assert!(guard.iter().all(|byte| *byte == 0));

        // 水位/边界检查仍然按槽（base..end），守卫带里的 SP 一律算溢出。
        let floor = pool.base(first) as usize + CANARY_LEN;
        assert_eq!(
            pool.observe_sp(first, floor - 1),
            Err(StackPoolError::StackOverflow { sp: floor - 1 })
        );
    }

    #[test]
    fn slot_stride_rounds_non_32_multiple_slots_up() {
        // 528 不是 32 的倍数：528 + 32 = 560，向上取整到 576。
        assert_eq!(stride_for(528, 32), 576);
        let mut arena = GuardArena::<{ arena_bytes_for(2, 528, 32) }>::new();
        let mut pool = StackPool::<528, 2, 32>::new(arena.base());
        assert_eq!(arena_bytes_for(2, 528, 32), 1152);
        let first = pool.acquire().unwrap();
        let second = pool.acquire().unwrap();
        assert_eq!(
            pool.base(second) as usize - pool.base(first) as usize,
            576
        );
        // 守卫带仍然 32 字节对齐，可以编程成一个 region。
        assert_eq!(pool.guard_base(1) as usize % MIN_GUARD_BYTES, 0);
        assert_eq!((pool.guard_base(1) as usize) - (pool.guard_base(0) as usize), 576);
    }

    #[test]
    fn guard_bytes_zero_keeps_s52_compact_layout() {
        // 宿主/旧配置的布局契约：guard=0 时间距就是槽大小，没有对齐取整。
        assert_eq!(stride_for(528, 0), 528);
        let mut arena = GuardArena::<{ arena_bytes_for(2, 528, 0) }>::new();
        let mut pool = StackPool::<528, 2, 0>::new(arena.base());
        let first = pool.acquire().unwrap();
        let second = pool.acquire().unwrap();
        assert_eq!(
            pool.base(second) as usize - pool.base(first) as usize,
            528
        );
        assert_eq!(pool.guard_bytes(), 0);
    }
}
