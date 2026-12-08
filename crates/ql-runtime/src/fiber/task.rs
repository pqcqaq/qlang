//! 任务与作用域的堆上表示，以及新任务启动栈的伪造。
//!
//! 一个 [`QlTask`] 持有：保存的栈指针、fiber 栈、thunk、env/out 缓冲以及调度状态。
//! 句柄在所有权的意义上归调用方（scope 挂靠的任务归 scope），生命周期规则见
//! `crates/ql-runtime/task.md`。

use std::alloc::{Layout, alloc, dealloc};
use std::ptr;
use std::sync::atomic::AtomicBool;

use super::stack::Stack;
use super::switch;
use super::trap;

/// 任务句柄里的调试魔数，用于尽早识破明显的野指针（不能识破释放后复用）。
const TASK_MAGIC: u64 = 0x514C_5254_4153_4B30;

/// 任务 `env` 缓冲的对齐。
///
/// codegen 的任务帧按语言 ABI 的标量/指针对齐写 `env`：最大标量（`i64`/指针）
/// 与 16B callable 聚合（`{ ptr, ptr }`，S2 的 `go` 闭包帧）都只要求 8 字节，
/// 捕获值按 `loadable_abi_layout` 逐个 `store`/`load` 时使用的对齐也不超过 8。
/// 与 `thread::ENV_ALIGN`（阻塞 worker 的 env 缓冲）保持一致。
const TASK_ENV_ALIGN: usize = 8;

/// 暴露魔数给句柄校验使用。
pub(crate) const fn task_magic() -> u64 {
    TASK_MAGIC
}

/// fiber 的生命周期状态（由调度器独占推进）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TaskState {
    /// 在就绪队列里（或刚 spawn 尚未被调度）。
    Ready,
    /// 正在运行。
    Running,
    /// 阻塞：join 等待 / park / 被唤醒前。
    Blocked,
    /// 已结束，结果指针可读，等待 free。
    Done,
}

/// fiber 的唯一等待者。S0 不允许一个任务被两处同时 join（双等待者会 trap）。
#[derive(Clone, Copy)]
pub(crate) enum Waiter {
    None,
    /// 根上下文（发起 spawn 的 OS 线程）在等它。
    Root,
    /// 另一个 fiber 在等它。
    Fiber(*mut QlTask),
}

/// 任务体签名：codegen 传入的 `thunk(env, out)`；`env` 是环境拷贝，`out` 是结果
/// 缓冲。宿主与裸机（`foundation::task_table::Thunk`）逐字同形。
pub(crate) type Thunk = extern "C" fn(*mut u8, *mut u8);

/// 面向 codegen 的不透明任务句柄。
pub struct QlTask {
    pub(crate) magic: u64,
    pub(crate) id: u64,
    /// 登记该任务的 OS 线程 epoch（S4.0）：任务句柄线程亲和，跨线程使用会 trap。
    pub(crate) owner_epoch: u64,
    /// 上下文切换保存的栈指针（bootstrap 前指向伪造的入口保存区）。
    pub(crate) sp: *mut u8,
    pub(crate) stack: Stack,
    pub(crate) stack_reclaimed: bool,
    pub(crate) thunk: Thunk,
    /// env 字节的私有拷贝（thunk 的第一个参数）。
    pub(crate) env: *mut u8,
    pub(crate) env_size: usize,
    /// out 缓冲（thunk 的第二个参数，也是 `join`/`result` 的返回值）。
    pub(crate) out: *mut u8,
    pub(crate) out_size: usize,
    pub(crate) state: TaskState,
    pub(crate) done: bool,
    pub(crate) joined: bool,
    /// 取消位：S4.0 起用原子量存，为 S4.4 的跨线程取消预留（S-09 语义不变：
    /// 只置位，不抢占）。读写都用 SeqCst，与工作线程的完成事件统一。
    pub(crate) cancelled: AtomicBool,
    /// 已脱管：所有权交给运行时，任务结束后由回收路径释放记录、栈与结果
    /// 缓冲（A-03 / T-05）。脱管任务不再被 join 或 nursery 等待。
    pub(crate) detached: bool,
    /// park 前的 wake 许可：避免"唤醒早于 park"导致丢失唤醒。
    pub(crate) wake_pending: bool,
    pub(crate) joiner: Waiter,
    /// 调试用的阻塞原因（deadlock trap 会打印）。
    pub(crate) wait_reason: &'static str,
    pub(crate) wait_target: *mut QlTask,
    /// 挂靠的 nursery；非空时由 `qlrt_scope_exit` 负责 join + free。
    pub(crate) scope: *mut QlScope,
    /// 当前 fiber 自己打开的嵌套作用域栈（根上下文的作用域栈在调度器里）。
    pub(crate) scopes: Vec<*mut QlScope>,
}

/// 面向 codegen 的不透明 nursery 作用域句柄。
pub struct QlScope {
    pub(crate) tasks: Vec<*mut QlTask>,
}

impl QlTask {
    /// 分配任务、拷贝 env、分配 out 缓冲与栈，并伪造启动帧。
    ///
    /// # Safety
    ///
    /// - `env` 在 `env_size > 0` 时必须指向至少 `env_size` 字节可读内存；
    /// - `thunk` 必须是非空、有效的 C-ABI 函数指针。
    pub(crate) unsafe fn create(
        thunk: Thunk,
        env: *const u8,
        env_size: usize,
        out_size: usize,
        stack_size: usize,
        id: u64,
        owner_epoch: u64,
    ) -> *mut QlTask {
        unsafe {
            let env_copy = if env_size == 0 {
                ptr::null_mut()
            } else {
                if env.is_null() {
                    trap::trap("qlrt_task_spawn: env is null but env_size > 0");
                }
                // 对齐必须覆盖 thunk 从任务帧载入的值：S2 的 `go` callable 帧
                // 以 align 8 载入 16B callable，直接调用帧的标量/指针实参同样
                // 不超过 8；`copy_nonoverlapping` 只搬字节，对齐由分配保证。
                let layout = Layout::from_size_align(env_size, TASK_ENV_ALIGN)
                    .expect("env layout is valid non-zero size");
                let dst = alloc(layout);
                if dst.is_null() {
                    std::alloc::handle_alloc_error(layout);
                }
                debug_assert_eq!(
                    dst as usize % TASK_ENV_ALIGN,
                    0,
                    "task env allocation must honour TASK_ENV_ALIGN"
                );
                ptr::copy_nonoverlapping(env, dst, env_size);
                dst
            };
            let out_alloc_size = out_size.max(1);
            // out 是 join/result 按结果类型的对齐读取的缓冲；16 覆盖当前 ABI 的
            // 所有结果类型（含 16B 聚合），与栈分配对齐保持一致。
            let out_layout =
                Layout::from_size_align(out_alloc_size, 16).expect("out layout is valid");
            let out = alloc(out_layout);
            if out.is_null() {
                std::alloc::handle_alloc_error(out_layout);
            }
            ptr::write_bytes(out, 0, out_alloc_size);
            let stack = Stack::allocate(stack_size);
            stack.write_canary();
            let task = QlTask {
                magic: TASK_MAGIC,
                id,
                owner_epoch,
                sp: ptr::null_mut(),
                stack,
                stack_reclaimed: false,
                thunk,
                env: env_copy,
                env_size,
                out,
                out_size,
                state: TaskState::Ready,
                done: false,
                joined: false,
                cancelled: AtomicBool::new(false),
                detached: false,
                wake_pending: false,
                joiner: Waiter::None,
                wait_reason: "",
                wait_target: ptr::null_mut(),
                scope: ptr::null_mut(),
                scopes: Vec::new(),
            };
            let task = Box::into_raw(Box::new(task));
            fabricate_start_frame(task);
            task
        }
    }

    /// 提前释放栈内存（任务完成时由调度器调用；重复调用安全）。
    pub(crate) fn reclaim_stack(&mut self) {
        if !self.stack_reclaimed {
            self.stack.reclaim();
            self.stack_reclaimed = true;
        }
    }
}

impl Drop for QlTask {
    fn drop(&mut self) {
        // SAFETY: 两个缓冲区都由 create 用对应布局分配且只在这里释放一次。
        unsafe {
            if !self.env.is_null() {
                dealloc(
                    self.env,
                    Layout::from_size_align_unchecked(self.env_size, TASK_ENV_ALIGN),
                );
            }
            if !self.out.is_null() {
                let size = self.out_size.max(1);
                dealloc(self.out, Layout::from_size_align_unchecked(size, 16));
            }
        }
        // 栈由 Stack 的 Drop 兜底释放（若已被调度器回收则是空操作）。
    }
}

/// 在栈顶伪造一份"切换保存区"，让第一次切到该任务时直接 `ret` 进 bootstrap。
///
/// # Safety
///
/// `task` 必须是刚由 `create` 分配、尚未入队的任务。
unsafe fn fabricate_start_frame(task: *mut QlTask) {
    unsafe {
        let task_ref = &mut *task;
        let top = task_ref.stack.top();
        let save_base = top.sub(switch::STACK_HEAD_RESERVED);
        debug_assert_eq!(
            save_base as usize % 16,
            0,
            "bootstrap save area must be 16-byte aligned"
        );
        ptr::write_bytes(save_base, 0, switch::STACK_HEAD_RESERVED);
        // 返回地址槽：恢复上下文后的 `ret` 落到 bootstrap trampoline。
        let return_slot = save_base.add(switch::SAVE_AREA_SIZE) as *mut usize;
        *return_slot = switch::bootstrap as unsafe extern "C" fn() as usize;
        // rbx 槽：bootstrap 从 rbx 取任务指针并作为第一个参数传给 qlrt_task_body。
        let rbx_slot = save_base.add(switch::RBX_SLOT_OFFSET) as *mut usize;
        *rbx_slot = task as usize;
        // MXCSR：与正常线程一致的默认值。
        let mxcsr_slot = save_base.add(switch::MXCSR_SLOT_OFFSET) as *mut u32;
        *mxcsr_slot = switch::DEFAULT_MXCSR;
        task_ref.sp = save_base;
    }
}

#[cfg(test)]
mod tests {
    use super::super::stack::DEFAULT_STACK_SIZE;
    use super::*;

    /// 一个最小 thunk：测试只关心任务帧缓冲的分配，不真正调度。
    extern "C" fn noop_thunk(_env: *mut u8, _out: *mut u8) {}

    /// S2 的 `go` 闭包帧在任务帧里存一个 16B callable（`{ ptr, ptr }`，align 8），
    /// thunk 按 align 8 载入它；env 分配必须满足这个对齐，否则 dock 住的
    /// `load` 是未定义行为。out 是 join/result 按结果类型读取的缓冲，16 对齐
    /// 覆盖当前 ABI 的所有结果类型（含 16B 聚合）。
    #[test]
    fn task_env_and_out_are_aligned_for_callable_frames() {
        // 16B = 一个 callable 聚合；用 align 1 的数组证明对齐来自分配而不是入参。
        let env = [0u8; 16];
        let task = unsafe {
            QlTask::create(
                noop_thunk,
                env.as_ptr(),
                env.len(),
                8,
                DEFAULT_STACK_SIZE,
                1,
                0,
            )
        };
        unsafe {
            let task_ref = &*task;
            assert_eq!(
                task_ref.env as usize % TASK_ENV_ALIGN,
                0,
                "task env must be {TASK_ENV_ALIGN}-byte aligned"
            );
            assert_eq!(
                task_ref.out as usize % 16,
                0,
                "task out must be 16-byte aligned"
            );
            // SAFETY: `create` 刚返回、尚未入队的任务由调用方独占，直接归还堆即可。
            drop(Box::from_raw(task));
        }
    }
}
