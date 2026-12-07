//! Fiber 感知的异步文件 I/O（S4.3，Windows IOCP）。
//!
//! # 为什么需要它
//!
//! S4.0 的 fiber 是协作式 M:1 调度：一个上下文只有在**主动阻塞**时才会让出线程。
//! 文件读写如果走同步 `ReadFile`，即使数据在磁盘上要等几十毫秒，整个线程（以及
//! 线程上所有 fiber）都被卡住；这正是 S4.3 要修的问题。方案 B（加法式）在
//! `std.io` 里新增 `AsyncFile`，它的 `read` / `write` 把操作投递到 IOCP 完成端口，
//! 由调度器在“没有可运行上下文”时亲自收完成包，再唤醒对应的 fiber。
//!
//! **准确契约（2026-12-07 实测订正）：提交本身发生在 fiber 线程上，不是零阻塞的。**
//! `ReadFile` 在把请求交给内核时可能**先同步拷贝**调用方缓冲区（缓存页命中、或大
//! 缓冲的内联拷贝），完成之后才返回 `ERROR_IO_PENDING` 并 park 当前 fiber。因此
//! **大缓冲读可以把这个 fiber（以及它所在线程）拖住 ~100 ms 以上**——512 MiB 读实测
//! 单次停顿 154–167 ms（同线程 ticker 的 `max_gap` 129–156 ms）、64 MiB 约 17–19 ms、
//! 4 KiB 只有 1–2 ms；改走 `spawn_blocking` 读 512 MiB 时 ticker `max_gap` 仅 1 ms
//! （完全让出）。经 `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS` 的内联完成（第 2 点）同样
//! 省不掉这次拷贝。异步**完成**语义仍然正确（结果经完成包交付、在途计数与 `cancel`
//! 记账不变、park 期间确实让出线程）；不成立的是「提交不阻塞」。在 P1（完成包与计算
//! overlap 的调度改进）之前，大读应走 worker 路径（`spawn_blocking`）或分块读，不要
//! 指望 `AsyncFile.read` 在提交阶段让出线程。
//!
//! # 设计要点（见 docs/design/concurrency.md §11.4）
//!
//! 1. **没有 reactor 线程**。新增一条后台线程会让“谁持有调度器状态”变复杂
//!    （S0 的单线程模型是整套 ABI 的前提）。这里反过来用：当所有上下文都阻塞、
//!    且有 I/O 在途时，owner 线程直接 `GetQueuedCompletionStatus` 阻塞等完成包；
//!    完成回调只做 `deliver_wake`，**绝不在完成回调里切栈**（S-10：外部等待
//!    不算死锁；也不存在“在完成端口线程上恢复 fiber”这种栈池/线程安全问题）。
//! 2. **提交路径优先同步完成**。句柄关联完成端口后立刻打开
//!    `FILE_SKIP_COMPLETION_PORT_ON_SUCCESS`：`ReadFile` / `WriteFile` 直接返回
//!    TRUE 的操作不会投递完成包，结果就地可取；只有 `ERROR_IO_PENDING` 才登记
//!    完成包并 park。注意这**只**省掉「完成包 + 调度器往返」，**不省内核同步拷贝**：
//!    大缓冲读在这条路径上照样先在 fiber 线程上同步拷贝（见上文「准确契约」）。
//!    命中的是缓存页时这条路径占多数，它对小缓冲和同步 I/O 一样快，但语义仍属于
//!    `AsyncFile`。
//! 3. **文件位置由运行时自己维护**。每次读/写都把目标偏移写进
//!    `OVERLAPPED.Offset / OffsetHigh`，`seek` 只改运行时里的 `position`，
//!    因此 seek 不产生系统调用，也不会和尚未完成的 I/O 争抢“系统文件指针”。
//! 4. **一次一个在途操作**。`AsyncFile` 在 QL 侧是 move-only 的所有者类型，
//!    同一时刻不可能有两个上下文合法地操作同一个文件对象；完成回调据此可以
//!    无条件写回 `position`。若将来要支持共享句柄的多路并发，需要在这里加锁。
//! 5. **平台与 feature**。IOCP 后端只在 Windows + `feature = "reactor"` 下编译；
//!    其它平台退化为同步实现 [`sync_backend`]，`qlrt_io_*` 符号集合不变
//!    （plan §6.1：同一份 `std.io` 源码两种构建语义一致，只是不再有并发收益）。
//!    取消、超时、pending 诊断在同步后端里是“恒为空操作 / 0”，文档里写明。
//!
//! # 超时诊断
//!
//! 所有上下文都阻塞在 I/O 上时，如果长时间没有任何完成包（驱动/文件系统卡死、
//! 或程序把读到永远不会就绪的句柄），调度器不能无限等：`QL_RT_IO_TIMEOUT_MS`
//! （默认 30000）到期后以可读陷阱报告，而不是无声挂起。

use std::sync::OnceLock;
use std::time::Duration;

/// 文件对象句柄的魔术字：任何 `qlrt_io_*` 在解引用前先验，坏指针或重复 close
/// 会得到可读诊断而不是未定义行为。`"QLIOFILE"` 的 ASCII。
pub(crate) const FILE_MAGIC: u64 = 0x514C_494F_4649_4C45;

/// 打开模式，与 QL `std.io.OpenMode` 的编码一致。
pub(crate) const MODE_READ: i32 = 0;
pub(crate) const MODE_WRITE: i32 = 1;
pub(crate) const MODE_APPEND: i32 = 2;

/// 取消完成包的结果编码（与“字节数 / 错误 -1”区分开）。
pub(crate) const RESULT_CANCELLED: i64 = -2;
/// 失败的结果编码。
pub(crate) const RESULT_ERROR: i64 = -1;

/// 所有上下文都阻塞在 I/O 上时等待完成包的耐心上限（毫秒）。
pub(crate) const IO_PATIENCE_ENV: &str = "QL_RT_IO_TIMEOUT_MS";
pub(crate) const DEFAULT_IO_PATIENCE_MS: u64 = 30_000;

/// 单次 pump 的等待上限：足够吸收一次磁盘完成，又不会让“I/O + 通道/worker
/// 混合等待”里的其它分支饿死。
pub(crate) const PUMP_SLICE: Duration = Duration::from_millis(2);

/// 读取 I/O 耐心配置；解析失败回退默认值（诊断配置不应该让运行时启动失败）。
pub(crate) fn io_patience() -> Duration {
    static PATIENCE: OnceLock<Duration> = OnceLock::new();
    *PATIENCE.get_or_init(|| {
        let millis = std::env::var(IO_PATIENCE_ENV)
            .ok()
            .and_then(|raw| raw.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_IO_PATIENCE_MS);
        Duration::from_millis(millis.max(1))
    })
}

/// 后端契约（IOCP 与同步兜底各实现一份，ABI 只经这里分发）：
///
/// - `open(path, mode)`：`path` 是 NUL 结尾的 UTF-16；成功返回包装后的文件对象，
///   失败返回 null。
/// - `read(file, buffer, capacity)`：返回读到的字节数（0 表示 EOF），`-1` 失败，
///   `-2` 表示操作被取消。
/// - `write(file, buffer, length)`：返回写入字节数，`-1` / `-2` 同上。
/// - `seek(file, offset, whence)`：返回新的绝对位置，`-1` 失败（whence: 0/1/2）。
/// - `size(file)` / `flush(file)` / `close(file)` / `cancel(file)` / `pending(file)`。
/// - `backend_kind()`：1 = IOCP reactor，0 = 同步兜底。
#[cfg(all(windows, feature = "reactor"))]
pub(crate) use iocp::{
    backend_kind, cancel, close, flush, open, pending, pump, read, seek, size, write,
};
#[cfg(not(all(windows, feature = "reactor")))]
pub(crate) use sync_backend::{
    backend_kind, cancel, close, flush, open, pending, read, seek, size, write,
};

// ============================================================================
// IOCP 后端（Windows + feature = "reactor"）
// ============================================================================

#[cfg(all(windows, feature = "reactor"))]
mod iocp {
    //! Windows `CreateIoCompletionPort` 后端。
    //!
    //! 时序（一个异步读）：
    //!
    //! ```text
    //! fiber A: qlrt_io_read
    //!   ReadFile(handle, OVERLAPPED{Offset=pos})
    //!     ├─ 同步完成 → 返回字节数，A 继续跑（不产生完成包）
    //!     └─ ERROR_IO_PENDING
    //!          file.pending += 1
    //!          sched::block_on_io("io read")      ← 计入 io_waiters
    //!            take_next(): 没有可运行上下文
    //!              io_waiters > 0 → GetQueuedCompletionStatus(PUMP_SLICE)
    //!                超时 → 继续 pump（累计到 io_patience 就报死锁）
    //!                完成包到达 → complete(op)
    //!                  GetOverlappedResult → 字节数/错误/取消
    //!                  file.position += 字节数; file.pending -= 1
    //!                  sched::deliver_wake(fiber A)   ← 只入就绪队列，不切栈
    //!          take_next() 返回 fiber A
    //!   A 从 block_on_io 返回，读 op.result 得到字节数
    //! ```

    use std::ffi::c_void;
    use std::ptr;

    use super::{FILE_MAGIC, MODE_APPEND, MODE_READ, MODE_WRITE, RESULT_CANCELLED, RESULT_ERROR};
    use crate::fiber::task::QlTask;
    use crate::fiber::{owner, sched, trap};

    /// Win32 `HANDLE`；用裸指针表示，避免引入 `windows-sys` 依赖（与 stack.rs 一致）。
    type Handle = *mut c_void;

    const INVALID_HANDLE_VALUE: Handle = usize::MAX as Handle;
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_SHARE_DELETE: u32 = 0x0000_0004;
    const CREATE_ALWAYS: u32 = 2;
    const OPEN_EXISTING: u32 = 3;
    const OPEN_ALWAYS: u32 = 4;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    /// 同步完成时不投递完成包（Vista+，`SetFileCompletionNotificationModes`）。
    const FILE_SKIP_COMPLETION_PORT_ON_SUCCESS: u8 = 1;
    const ERROR_IO_PENDING: u32 = 997;
    const ERROR_HANDLE_EOF: u32 = 38;
    const ERROR_OPERATION_ABORTED: u32 = 995;
    const ERROR_NOT_FOUND: u32 = 1168;

    // 手写 kernel32 声明：ql-runtime 不额外依赖 `windows-sys`。
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateIoCompletionPort(
            file: Handle,
            existing: Handle,
            key: usize,
            threads: u32,
        ) -> Handle;
        fn GetQueuedCompletionStatus(
            port: Handle,
            transferred: *mut u32,
            key: *mut usize,
            overlapped: *mut *mut Overlapped,
            timeout: u32,
        ) -> i32;
        fn GetOverlappedResult(
            file: Handle,
            overlapped: *mut Overlapped,
            transferred: *mut u32,
            wait: i32,
        ) -> i32;
        fn ReadFile(
            file: Handle,
            buffer: *mut c_void,
            length: u32,
            transferred: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn WriteFile(
            file: Handle,
            buffer: *const c_void,
            length: u32,
            transferred: *mut u32,
            overlapped: *mut Overlapped,
        ) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            creation: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetFileSizeEx(handle: Handle, size: *mut i64) -> i32;
        fn SetFileCompletionNotificationModes(handle: Handle, flags: u8) -> i32;
        fn CancelIoEx(handle: Handle, overlapped: *mut Overlapped) -> i32;
        fn FlushFileBuffers(handle: Handle) -> i32;
        fn GetLastError() -> u32;
    }

    /// `OVERLAPPED` 在 x64 上的布局（32 字节）：两个 `usize` 状态字、偏移联合
    /// （`Offset` + `OffsetHigh`）、事件句柄。IOCP 下事件句柄必须为 null。
    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        event: Handle,
    }

    impl Overlapped {
        fn at(position: i64) -> Self {
            Self {
                internal: 0,
                internal_high: 0,
                offset: position as u32,
                offset_high: (position >> 32) as u32,
                event: ptr::null_mut(),
            }
        }
    }

    #[derive(Clone, Copy)]
    enum OpKind {
        Read,
        Write,
    }

    /// 一个在途 I/O 的完成信息。生命周期：提交方在自己的栈上放 `Box<PendingOp>`，
    /// 完成包里的 `OVERLAPPED*` 就指向它；只有提交方从 `block_on_io` 返回后才释放。
    struct PendingOp {
        /// 必须是第一个字段：完成包回传的是 `&mut overlapped` 的地址，
        /// 这里按同一地址把 `OVERLAPPED*` 转回 `PendingOp*`（`repr(C)` 保证偏移 0）。
        overlapped: Overlapped,
        file: *mut QlIoFile,
        /// 等这个 I/O 的上下文；null 表示根上下文。
        task: *mut QlTask,
        kind: OpKind,
        /// 完成回调写入的结果：字节数、`RESULT_ERROR` 或 `RESULT_CANCELLED`。
        result: i64,
    }

    /// 运行时文件对象；QL 侧的 `AsyncFile` 只持有它的裸指针。
    pub(crate) struct QlIoFile {
        magic: u64,
        owner_epoch: owner::OwnerEpoch,
        handle: Handle,
        mode: i32,
        /// 下一次读/写使用的绝对偏移，由运行时维护（见模块文档第 3 点）。
        position: i64,
        /// 该句柄上尚未完成的 I/O 数量：close 时据此报可读错误而不是悬空。
        pending: usize,
    }

    thread_local! {
        /// 每线程一个完成端口；第一次打开文件时创建，之后所有句柄关联到它。
        static PORT: std::cell::RefCell<Option<Handle>> =
            const { std::cell::RefCell::new(None) };
    }

    /// 取本线程完成端口，没有就创建。创建失败返回 `None`（调用方按打开失败处理）。
    fn completion_port() -> Option<Handle> {
        PORT.with(|slot| {
            let mut slot = slot.borrow_mut();
            if slot.is_none() {
                // threads = 1：收完成包的是 owner 线程自己，不需要内核起工作线程。
                // SAFETY: 参数只有 `INVALID_HANDLE_VALUE` 表示“只创建端口，不关联句柄”。
                let port =
                    unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, ptr::null_mut(), 0, 1) };
                if port.is_null() || port == INVALID_HANDLE_VALUE {
                    return None;
                }
                *slot = Some(port);
            }
            *slot
        })
    }

    /// 收完成包并唤醒对应上下文；返回这一轮是否收到过完成包。
    ///
    /// 只在调度器确认“没有可运行上下文且至少一个上下文阻塞在 I/O 上”时调用。
    /// `timeout` 是第一次等待的上限；收到包之后继续以 0 超时排空队列，
    /// 避免一次只唤醒一个上下文。
    pub(crate) fn pump(timeout: std::time::Duration) -> bool {
        let Some(port) = completion_port() else {
            return false;
        };
        let mut completed = false;
        loop {
            let wait = if completed {
                0
            } else {
                timeout.as_millis().min(u128::from(u32::MAX)) as u32
            };
            let mut transferred: u32 = 0;
            let mut key: usize = 0;
            let mut overlapped: *mut Overlapped = ptr::null_mut();
            // SAFETY: 端口来自 CreateIoCompletionPort；输出指针指向本栈局部变量。
            let ok = unsafe {
                GetQueuedCompletionStatus(port, &mut transferred, &mut key, &mut overlapped, wait)
            };
            if overlapped.is_null() {
                // 超时（WAIT_TIMEOUT）或端口关闭：两种都没有完成包可处理。
                // `ok` 在这里没有更多信息量，保留读取以免编译器告警。
                let _ = ok;
                return completed;
            }
            // 完成包可能带失败状态（ok == 0）；结果统一交给 complete() 判定。
            let _ = key;
            // SAFETY: 提交方用 `&mut op.overlapped`（即 PendingOp 首字段的地址）登记，
            // 且 PendingOp 还活在提交方栈上，所以这个地址可以转回 PendingOp。
            unsafe { complete(overlapped as *mut PendingOp) };
            completed = true;
        }
    }

    /// 处理一个完成包：取回真实结果、更新文件位置、唤醒等待上下文。
    ///
    /// # Safety
    ///
    /// `op` 必须是提交时仍然存活的 `PendingOp` 指针。
    unsafe fn complete(op: *mut PendingOp) {
        unsafe {
            let pending = &mut *op;
            let file = &mut *pending.file;
            let mut bytes: u32 = 0;
            // SAFETY: overlapped 属于 pending；句柄有效（close 在有在途 I/O 时会 trap）。
            let ok = GetOverlappedResult(file.handle, &mut pending.overlapped, &mut bytes, 0);
            let status = if ok != 0 {
                i64::from(bytes)
            } else {
                match GetLastError() {
                    // 异步路径上“读越过 EOF”以失败返回；语义上是 EOF，不是错误。
                    ERROR_HANDLE_EOF => 0,
                    ERROR_OPERATION_ABORTED => RESULT_CANCELLED,
                    _ => RESULT_ERROR,
                }
            };
            if matches!(pending.kind, OpKind::Read | OpKind::Write) && status >= 0 {
                // pending 期间没有别的上下文能操作这个文件对象（见模块文档第 4 点）。
                file.position = file.position.saturating_add(status);
            }
            file.pending -= 1;
            pending.result = status;
            // 只唤醒、不切栈：完成回调不能碰 fiber 栈（S4.3 约束）。
            sched::deliver_wake(pending.task);
        }
    }

    /// 校验文件对象指针；坏指针直接给出可读陷阱（不返回错误码，因为这是程序错误）。
    fn validate(file: *mut QlIoFile) {
        if file.is_null() {
            trap::trap("fiber I/O: null file handle");
        }
        // SAFETY: 调用方保证指针来自 open（或调用了 close 之后的悬空指针——
        // 那种情况会命中 magic 检查）。这里只读魔数和 epoch，不碰其它字段。
        unsafe {
            if (*file).magic != FILE_MAGIC {
                trap::trap("fiber I/O: invalid file handle (magic mismatch); was it closed twice?");
            }
            let epoch = owner::current_epoch();
            if (*file).owner_epoch != epoch {
                trap::trap(
                    "fiber I/O: file handle belongs to a different OS thread; \
                     open and use it on the same thread",
                );
            }
        }
    }

    /// 取可变的文件对象引用；先校验。
    ///
    /// # Safety
    ///
    /// `file` 必须来自 `open` 且尚未 `close`。
    unsafe fn file_mut<'a>(file: *mut u8) -> &'a mut QlIoFile {
        let raw = file.cast::<QlIoFile>();
        validate(raw);
        // SAFETY: 由调用方契约与 validate 共同保证。
        unsafe { &mut *raw }
    }

    /// 取 NUL 结尾 UTF-16 路径（最多 32768 个码元，Windows 路径上限）。
    ///
    /// 返回的向量自己补一个 NUL 结尾：`CreateFileW` 需要以 NUL 结尾的缓冲，
    /// 而回调方给的指针只在调用期间有效，不能长期借用。
    ///
    /// # Safety
    ///
    /// `pointer` 必须指向 NUL 结尾且可读的 UTF-16 串。
    unsafe fn decode_wide(pointer: *const u16) -> Vec<u16> {
        let mut length = 0usize;
        while length < 32_768 {
            // SAFETY: 调用方保证串可读且以 NUL 结尾。
            if unsafe { *pointer.add(length) } == 0 {
                break;
            }
            length += 1;
        }
        let mut units = if length == 0 {
            Vec::new()
        } else {
            // SAFETY: 同上的可读性契约。
            unsafe { std::slice::from_raw_parts(pointer, length) }.to_vec()
        };
        units.push(0);
        units
    }

    /// 打开文件：创建/关联完成端口、打开 overlapped 语义、读初始位置。
    ///
    /// # Safety
    ///
    /// `path` 必须是 NUL 结尾的 UTF-16 串。
    pub(crate) unsafe fn open(path: *const u16, mode: i32) -> *mut u8 {
        unsafe {
            if path.is_null() || !matches!(mode, MODE_READ | MODE_WRITE | MODE_APPEND) {
                return ptr::null_mut();
            }
            let wide = decode_wide(path);
            if wide.len() <= 1 {
                // 只有结尾 NUL：空路径不是合法文件。
                return ptr::null_mut();
            }
            let Some(port) = completion_port() else {
                return ptr::null_mut();
            };
            let (access, creation) = match mode {
                // 读写模式也带 GENERIC_READ：seek/size 之后的读不需要重新打开，
                // 且 QL 侧类型不禁止读；写模式的实际写入权限由 CREATE_ALWAYS 决定。
                MODE_READ => (GENERIC_READ, OPEN_EXISTING),
                MODE_WRITE => (GENERIC_READ | GENERIC_WRITE, CREATE_ALWAYS),
                _ => (GENERIC_READ | GENERIC_WRITE, OPEN_ALWAYS),
            };
            // SAFETY: wide 是 NUL 结尾的 UTF-16；其余参数是常量。
            let handle = CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null_mut(),
                creation,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return ptr::null_mut();
            }
            // SAFETY: handle 是刚打开的句柄；port 是本线程完成端口。
            let associated = CreateIoCompletionPort(handle, port, 0, 0);
            if associated.is_null() {
                // SAFETY: handle 已打开且尚未关联成功，没有在途 I/O。
                let _ = CloseHandle(handle);
                return ptr::null_mut();
            }
            // 关联之后再设置“同步完成不投递完成包”：提交路径据此可以直接拿结果。
            // SAFETY: handle 有效；flags 是文档定义的单比特。
            if SetFileCompletionNotificationModes(handle, FILE_SKIP_COMPLETION_PORT_ON_SUCCESS) == 0
            {
                // 拿不到这个模式就无法区分“同步完成”和“稍后还有完成包”，
                // 会重复唤醒/重复释放，宁可打开失败也不进入该状态。
                let _ = CloseHandle(handle);
                return ptr::null_mut();
            }
            let position = if mode == MODE_APPEND {
                let size = file_size(handle);
                if size < 0 {
                    let _ = CloseHandle(handle);
                    return ptr::null_mut();
                }
                size
            } else {
                0
            };
            let file = Box::new(QlIoFile {
                magic: FILE_MAGIC,
                owner_epoch: owner::current_epoch(),
                handle,
                mode,
                position,
                pending: 0,
            });
            Box::into_raw(file).cast::<u8>()
        }
    }

    /// 查询文件大小；失败返回 `RESULT_ERROR`。
    fn file_size(handle: Handle) -> i64 {
        let mut size: i64 = 0;
        // SAFETY: handle 有效；size 指向本栈局部变量。
        if unsafe { GetFileSizeEx(handle, &mut size) } != 0 {
            size
        } else {
            RESULT_ERROR
        }
    }

    /// 异步读。返回字节数（0 = EOF）、`RESULT_ERROR` 或 `RESULT_CANCELLED`。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`；`buffer` 可写 `capacity` 字节。
    pub(crate) unsafe fn read(file: *mut u8, buffer: *mut u8, capacity: i64) -> i64 {
        unsafe {
            let file = file_mut(file);
            if buffer.is_null() || capacity < 0 || capacity > i64::from(u32::MAX) {
                return RESULT_ERROR;
            }
            if capacity == 0 {
                return 0;
            }
            let base = file.position;
            let mut pending = Box::new(PendingOp {
                overlapped: Overlapped::at(base),
                file: file as *mut QlIoFile,
                task: sched::current(),
                kind: OpKind::Read,
                result: RESULT_ERROR,
            });
            let mut transferred: u32 = 0;
            // SAFETY: 句柄 overlapped；缓冲区按 capacity 可写；pending 在本次调用期间存活。
            let ok = ReadFile(
                file.handle,
                buffer.cast::<c_void>(),
                capacity as u32,
                &mut transferred,
                &mut pending.overlapped,
            );
            if ok != 0 {
                // 同步完成：FILE_SKIP_COMPLETION_PORT_ON_SUCCESS 保证不会有完成包。
                file.position = base + i64::from(transferred);
                return i64::from(transferred);
            }
            match GetLastError() {
                ERROR_IO_PENDING => {
                    file.pending += 1;
                    sched::block_on_io("io read");
                    pending.result
                }
                // 位置在 EOF 或更后：同步返回失败，语义上是读到 0 字节。
                ERROR_HANDLE_EOF => 0,
                _ => RESULT_ERROR,
            }
        }
    }

    /// 异步写。返回写入字节数、`RESULT_ERROR` 或 `RESULT_CANCELLED`。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`；`buffer` 可读 `length` 字节。
    pub(crate) unsafe fn write(file: *mut u8, buffer: *const u8, length: i64) -> i64 {
        unsafe {
            let file = file_mut(file);
            if buffer.is_null() || length < 0 || length > i64::from(u32::MAX) {
                return RESULT_ERROR;
            }
            if length == 0 {
                return 0;
            }
            // 追加模式：每次写都从当时的文件末尾开始（与 C 的 "ab" 语义一致）。
            let base = if file.mode == MODE_APPEND {
                file_size(file.handle)
            } else {
                file.position
            };
            if base < 0 {
                return RESULT_ERROR;
            }
            let mut pending = Box::new(PendingOp {
                overlapped: Overlapped::at(base),
                file: file as *mut QlIoFile,
                task: sched::current(),
                kind: OpKind::Write,
                result: RESULT_ERROR,
            });
            let mut transferred: u32 = 0;
            // SAFETY: 同 read：句柄 overlapped、缓冲区可读、pending 存活。
            let ok = WriteFile(
                file.handle,
                buffer.cast::<c_void>(),
                length as u32,
                &mut transferred,
                &mut pending.overlapped,
            );
            if ok != 0 {
                file.position = base + i64::from(transferred);
                return i64::from(transferred);
            }
            match GetLastError() {
                ERROR_IO_PENDING => {
                    file.pending += 1;
                    sched::block_on_io("io write");
                    pending.result
                }
                _ => RESULT_ERROR,
            }
        }
    }

    /// 移动逻辑文件位置。纯运行时操作，不产生系统调用，也不等待在途 I/O。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn seek(file: *mut u8, offset: i64, whence: i32) -> i64 {
        unsafe {
            let file = file_mut(file);
            let base = match whence {
                0 => 0,
                1 => file.position,
                2 => file_size(file.handle),
                _ => return RESULT_ERROR,
            };
            if base < 0 {
                return RESULT_ERROR;
            }
            let Some(target) = base.checked_add(offset) else {
                return RESULT_ERROR;
            };
            if target < 0 {
                return RESULT_ERROR;
            }
            file.position = target;
            target
        }
    }

    /// 文件大小。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn size(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            file_size(file.handle)
        }
    }

    /// 把缓冲刷到磁盘。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn flush(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            // SAFETY: handle 有效。
            if FlushFileBuffers(file.handle) != 0 {
                0
            } else {
                RESULT_ERROR
            }
        }
    }

    /// 该文件对象上在途的 I/O 数量（诊断/测试用）。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn pending(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            file.pending as i64
        }
    }

    /// 取消该句柄上全部在途 I/O；被取消的操作以 `RESULT_CANCELLED` 完成。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn cancel(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            if file.pending == 0 {
                return 0;
            }
            // SAFETY: handle 有效；null overlapped = 取消该句柄上所有请求。
            if CancelIoEx(file.handle, ptr::null_mut()) != 0 {
                return 0;
            }
            match GetLastError() {
                // 请求可能刚好在这之前完成：取消没有对象可取消，不算错误。
                ERROR_NOT_FOUND => 0,
                _ => RESULT_ERROR,
            }
        }
    }

    /// 关闭并释放文件对象；仍有在途 I/O 时是程序错误（先 cancel + wait）。
    ///
    /// # Safety
    ///
    /// `file` 是 `open` 返回且尚未 close 的指针（之后不得再使用）。
    pub(crate) unsafe fn close(file: *mut u8) -> i64 {
        unsafe {
            if file.is_null() {
                return RESULT_ERROR;
            }
            let raw = file.cast::<QlIoFile>();
            validate(raw);
            let owned = Box::from_raw(raw);
            if owned.pending != 0 {
                trap::trap(&format!(
                    "qlrt_io_close: {} I/O operation(s) still pending; call cancel and wait \
                     for the waiting fiber to finish before closing",
                    owned.pending
                ));
            }
            // SAFETY: 句柄是 owned 独占的，没有在途 I/O。
            let _ = CloseHandle(owned.handle);
            0
        }
    }

    /// 1 = IOCP reactor，0 = 同步兜底。
    pub(crate) const fn backend_kind() -> i32 {
        1
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// 每个测试一个唯一临时路径，避免并行测试互相踩。
        fn temp_path(tag: &str) -> std::path::PathBuf {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
            std::env::temp_dir().join(format!(
                "qlang-io-{tag}-{}-{serial}.tmp",
                std::process::id()
            ))
        }

        /// 把路径转成 NUL 结尾 UTF-16。
        fn wide(path: &std::path::Path) -> Vec<u16> {
            let mut units: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
            units.push(0);
            units
        }

        #[test]
        fn completion_port_is_created_once_per_thread() {
            let first = completion_port().expect("完成端口应能创建");
            let second = completion_port().expect("完成端口应能复用");
            assert_eq!(first, second);
            assert!(!first.is_null());
        }

        #[test]
        fn pump_reports_timeout_when_nothing_is_pending() {
            // 端口里没有完成包：pump 等满 timeout 后返回 false。
            let started = std::time::Instant::now();
            assert!(!pump(std::time::Duration::from_millis(5)));
            assert!(started.elapsed() >= std::time::Duration::from_millis(1));
        }

        #[test]
        fn async_roundtrip_reads_back_what_was_written() {
            let path = temp_path("roundtrip");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_WRITE);
                assert!(!file.is_null(), "写模式打开应成功");
                assert_eq!(write(file, b"hello async".as_ptr(), 11), 11);
                assert_eq!(flush(file), 0);
                assert_eq!(seek(file, 0, 0), 0);
                let mut buffer = [0u8; 11];
                assert_eq!(read(file, buffer.as_mut_ptr(), 11), 11);
                assert_eq!(&buffer, b"hello async");
                assert_eq!(size(file), 11);
                assert_eq!(pending(file), 0);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn seek_supports_all_three_whence_values() {
            let path = temp_path("seek");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_WRITE);
                assert!(!file.is_null());
                assert_eq!(write(file, b"abcdef".as_ptr(), 6), 6);
                assert_eq!(seek(file, -2, 2), 4);
                assert_eq!(seek(file, 1, 1), 5);
                assert_eq!(seek(file, 3, 0), 3);
                assert_eq!(seek(file, -1, 0), RESULT_ERROR);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn open_missing_file_reports_failure_without_leaking() {
            let path = temp_path("missing");
            let units = wide(&path);
            unsafe {
                // 读模式要求文件已存在：打开失败返回 null。
                assert!(open(units.as_ptr(), MODE_READ).is_null());
                // 无效模式同样拒绝。
                assert!(open(units.as_ptr(), 99).is_null());
            }
        }

        #[test]
        fn append_mode_writes_always_at_the_end() {
            let path = temp_path("append");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_APPEND);
                assert!(!file.is_null());
                assert_eq!(write(file, b"aa".as_ptr(), 2), 2);
                assert_eq!(write(file, b"bb".as_ptr(), 2), 2);
                assert_eq!(size(file), 4);
                // 回到开头也改不了追加语义：下一次写仍在末尾。
                assert_eq!(seek(file, 0, 0), 0);
                assert_eq!(write(file, b"cc".as_ptr(), 2), 2);
                assert_eq!(size(file), 6);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn backend_reports_iocp() {
            assert_eq!(backend_kind(), 1);
        }
    }
}

// ============================================================================
// 同步兜底后端（非 Windows，或未启用 reactor feature）
// ============================================================================

#[cfg_attr(all(windows, feature = "reactor"), allow(dead_code))]
mod sync_backend {
    //! 可移植同步实现：语义与 IOCP 后端一致，但每个操作当场完成。
    //!
    //! 用在两处：非 Windows 宿主（Linux/macOS 的 reactor 留到 P4），以及
    //! `--no-default-features --features hosted` 的构建。`cancel` / `pending`
    //! 恒为 0：同步实现里不存在在途操作，调用方代码无需分支。

    use std::io::{Read, Seek, SeekFrom, Write};

    use super::{FILE_MAGIC, MODE_APPEND, MODE_READ, MODE_WRITE, RESULT_ERROR};
    use crate::fiber::{owner, trap};

    /// 同步文件对象；QL 侧的 `AsyncFile` 只持有它的裸指针。
    pub(crate) struct QlIoFile {
        magic: u64,
        owner_epoch: owner::OwnerEpoch,
        file: std::fs::File,
        mode: i32,
    }

    /// 校验并取可变引用。
    ///
    /// # Safety
    ///
    /// `file` 必须来自 `open` 且尚未 `close`。
    unsafe fn file_mut<'a>(file: *mut u8) -> &'a mut QlIoFile {
        if file.is_null() {
            trap::trap("fiber I/O: null file handle");
        }
        let raw = file.cast::<QlIoFile>();
        // SAFETY: 调用方契约；这里只读魔数与 epoch。
        unsafe {
            if (*raw).magic != FILE_MAGIC {
                trap::trap("fiber I/O: invalid file handle (magic mismatch); was it closed twice?");
            }
            if (*raw).owner_epoch != owner::current_epoch() {
                trap::trap(
                    "fiber I/O: file handle belongs to a different OS thread; \
                     open and use it on the same thread",
                );
            }
            &mut *raw
        }
    }

    /// 解码 NUL 结尾 UTF-16 路径。
    ///
    /// # Safety
    ///
    /// `pointer` 必须指向 NUL 结尾且可读的 UTF-16 串。
    unsafe fn decode_wide(pointer: *const u16) -> String {
        let mut length = 0usize;
        while length < 32_768 {
            // SAFETY: 调用方保证串可读且以 NUL 结尾。
            if unsafe { *pointer.add(length) } == 0 {
                break;
            }
            length += 1;
        }
        if length == 0 {
            return String::new();
        }
        let units = unsafe { std::slice::from_raw_parts(pointer, length) };
        String::from_utf16_lossy(units)
    }

    /// 打开文件；失败返回 null。
    ///
    /// # Safety
    ///
    /// `path` 必须是 NUL 结尾的 UTF-16 串。
    pub(crate) unsafe fn open(path: *const u16, mode: i32) -> *mut u8 {
        unsafe {
            if path.is_null() || !matches!(mode, MODE_READ | MODE_WRITE | MODE_APPEND) {
                return std::ptr::null_mut();
            }
            let wide = decode_wide(path);
            if wide.is_empty() {
                return std::ptr::null_mut();
            }
            let opened = if mode == MODE_READ {
                std::fs::File::open(&wide)
            } else {
                let mut options = std::fs::OpenOptions::new();
                // 写/追加模式同样带读权限：与 IOCP 后端保持一致（seek 之后的
                // 读不需要重新打开），QL 侧 `AsyncFile` 也不限制这种用法。
                options.read(true).write(true).create(true);
                if mode == MODE_WRITE {
                    options.truncate(true);
                } else {
                    options.append(true);
                }
                options.open(&wide)
            };
            let Ok(file) = opened else {
                return std::ptr::null_mut();
            };
            let boxed = Box::new(QlIoFile {
                magic: FILE_MAGIC,
                owner_epoch: owner::current_epoch(),
                file,
                mode,
            });
            Box::into_raw(boxed).cast::<u8>()
        }
    }

    /// 同步读。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`；`buffer` 可写 `capacity` 字节。
    pub(crate) unsafe fn read(file: *mut u8, buffer: *mut u8, capacity: i64) -> i64 {
        unsafe {
            let file = file_mut(file);
            if buffer.is_null() || capacity < 0 || capacity as u64 > usize::MAX as u64 {
                return RESULT_ERROR;
            }
            if capacity == 0 {
                return 0;
            }
            let slice = std::slice::from_raw_parts_mut(buffer, capacity as usize);
            match file.file.read(slice) {
                Ok(bytes) => bytes as i64,
                Err(_) => RESULT_ERROR,
            }
        }
    }

    /// 同步写：`write_all` 保证与 IOCP 后端一样返回完整长度。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`；`buffer` 可读 `length` 字节。
    pub(crate) unsafe fn write(file: *mut u8, buffer: *const u8, length: i64) -> i64 {
        unsafe {
            let file = file_mut(file);
            if buffer.is_null() || length < 0 || length as u64 > usize::MAX as u64 {
                return RESULT_ERROR;
            }
            if length == 0 {
                return 0;
            }
            let slice = std::slice::from_raw_parts(buffer, length as usize);
            match file.file.write_all(slice) {
                Ok(()) => length,
                Err(_) => RESULT_ERROR,
            }
        }
    }

    /// 同步 seek。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn seek(file: *mut u8, offset: i64, whence: i32) -> i64 {
        unsafe {
            let file = file_mut(file);
            let from = match whence {
                0 => SeekFrom::Start(offset.max(0) as u64),
                1 => SeekFrom::Current(offset),
                2 => SeekFrom::End(offset),
                _ => return RESULT_ERROR,
            };
            match file.file.seek(from) {
                Ok(position) => position as i64,
                Err(_) => RESULT_ERROR,
            }
        }
    }

    /// 同步查询大小。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn size(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            match file.file.metadata() {
                Ok(metadata) => metadata.len() as i64,
                Err(_) => RESULT_ERROR,
            }
        }
    }

    /// 刷新缓冲。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn flush(file: *mut u8) -> i64 {
        unsafe {
            let file = file_mut(file);
            match file.file.flush() {
                Ok(()) => 0,
                Err(_) => RESULT_ERROR,
            }
        }
    }

    /// 同步实现里没有在途操作。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn pending(file: *mut u8) -> i64 {
        unsafe {
            let _ = file_mut(file);
            0
        }
    }

    /// 同步实现里没有可取消的操作：恒成功。
    ///
    /// # Safety
    ///
    /// `file` 来自 `open`。
    pub(crate) unsafe fn cancel(file: *mut u8) -> i64 {
        unsafe {
            let _ = file_mut(file);
            0
        }
    }

    /// 关闭并释放。
    ///
    /// # Safety
    ///
    /// `file` 是 `open` 返回且尚未 close 的指针（之后不得再使用）。
    pub(crate) unsafe fn close(file: *mut u8) -> i64 {
        unsafe {
            if file.is_null() {
                return RESULT_ERROR;
            }
            let raw = file.cast::<QlIoFile>();
            // 先校验再接管所有权：坏指针在 Box::from_raw 之前就 trap。
            {
                if (*raw).magic != FILE_MAGIC {
                    trap::trap(
                        "fiber I/O: invalid file handle (magic mismatch); was it closed twice?",
                    );
                }
            }
            drop(Box::from_raw(raw));
            0
        }
    }

    /// 0 = 同步兜底。
    pub(crate) const fn backend_kind() -> i32 {
        0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn temp_path(tag: &str) -> std::path::PathBuf {
            use std::sync::atomic::{AtomicU64, Ordering};
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
            std::env::temp_dir().join(format!(
                "qlang-io-sync-{tag}-{}-{serial}.tmp",
                std::process::id()
            ))
        }

        fn wide(path: &std::path::Path) -> Vec<u16> {
            let mut units: Vec<u16> = path.to_string_lossy().encode_utf16().collect();
            units.push(0);
            units
        }

        #[test]
        fn sync_backend_roundtrip_preserves_bytes() {
            let path = temp_path("roundtrip");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_WRITE);
                assert!(!file.is_null());
                assert_eq!(write(file, b"sync backend".as_ptr(), 12), 12);
                assert_eq!(flush(file), 0);
                assert_eq!(seek(file, 0, 0), 0);
                let mut buffer = [0u8; 12];
                assert_eq!(read(file, buffer.as_mut_ptr(), 12), 12);
                assert_eq!(&buffer, b"sync backend");
                assert_eq!(size(file), 12);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn sync_backend_seek_and_size_agree() {
            let path = temp_path("seek");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_WRITE);
                assert!(!file.is_null());
                assert_eq!(write(file, b"0123456789".as_ptr(), 10), 10);
                assert_eq!(seek(file, -4, 2), 6);
                assert_eq!(seek(file, 2, 1), 8);
                assert_eq!(seek(file, 1, 0), 1);
                assert_eq!(seek(file, -1, 0), 0);
                assert_eq!(size(file), 10);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn sync_backend_has_no_pending_work() {
            let path = temp_path("pending");
            let units = wide(&path);
            unsafe {
                let file = open(units.as_ptr(), MODE_WRITE);
                assert!(!file.is_null());
                assert_eq!(pending(file), 0);
                assert_eq!(cancel(file), 0);
                assert_eq!(close(file), 0);
            }
            let _ = std::fs::remove_file(&path);
        }

        #[test]
        fn sync_backend_rejects_missing_file() {
            let path = temp_path("missing");
            let units = wide(&path);
            unsafe {
                assert!(open(units.as_ptr(), MODE_READ).is_null());
                assert!(open(units.as_ptr(), 42).is_null());
            }
        }

        #[test]
        fn sync_backend_reports_synchronous_kind() {
            assert_eq!(backend_kind(), 0);
        }
    }
}
