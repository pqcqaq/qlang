//! S4.3 IOCP reactor 集成测试（Windows 专用）。
//!
//! 这里验证的是"`ReadFile` 真的挂起"的路径：命名管道客户端没有数据时，
//! `ReadFile` 返回 `ERROR_IO_PENDING`，fiber 必须阻塞在 `block_on_io` 上，
//! 由 owner 线程的完成端口收到完成包后再唤醒它。本地小文件的读写往往同步完成，
//! 走的是另一条分支（同步结果直接返回、不投递完成包），所以本文件刻意使用
//! 命名管道来制造真实在途 I/O。
//!
//! 陷阱（等待超时、坏句柄）会直接终止进程，无法在同一进程里断言，因此和
//! `tests/fiber.rs` 一样使用"子进程探针"：父测试用 `--exact` 启动同一个测试
//! 二进制，加载不同 env，断言"进程非 0 退出 + stderr 里有可读诊断"。

#![cfg(all(windows, feature = "reactor"))]

use std::ffi::c_void;
use std::ptr;
use std::time::{Duration, Instant};

use ql_runtime::fiber::{
    QlTask, qlrt_io_backend, qlrt_io_cancel, qlrt_io_close, qlrt_io_flush, qlrt_io_open,
    qlrt_io_pending, qlrt_io_read, qlrt_io_seek, qlrt_io_size, qlrt_io_worker_reads, qlrt_io_write,
    qlrt_task_join, qlrt_task_spawn, qlrt_task_yield, qlrt_thread_workers,
};

type Handle = *mut c_void;

/// 打开模式，与 stdlib `OpenMode` 和 runtime 的 `MODE_*` 一致。
const MODE_READ: i32 = 0;
const MODE_WRITE: i32 = 1;

/// `ConnectNamedPipe` 在客户端已经先连上时返回的错误码：属于正常情况。
const ERROR_PIPE_CONNECTED: u32 = 535;
const PIPE_ACCESS_OUTBOUND: u32 = 0x0000_0002;
const FILE_FLAG_FIRST_PIPE_INSTANCE: u32 = 0x0008_0000;
const INVALID_HANDLE_VALUE: isize = -1;

// ---------------------------------------------------------------------------
// kernel32：与 src/fiber/stack.rs 同样手写 extern，不引入新依赖。
// 只声明测试需要的四个函数；客户端句柄仍由 qlrt_io_open 打开。
// ---------------------------------------------------------------------------

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open_mode: u32,
        pipe_mode: u32,
        max_instances: u32,
        out_buffer_size: u32,
        in_buffer_size: u32,
        default_timeout: u32,
        security: *mut c_void,
    ) -> Handle;
    fn ConnectNamedPipe(handle: Handle, overlapped: *mut c_void) -> i32;
    fn DisconnectNamedPipe(handle: Handle) -> i32;
    fn WriteFile(
        handle: Handle,
        buffer: *const c_void,
        length: u32,
        written: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetLastError() -> u32;
}

// ---------------------------------------------------------------------------
// 管道夹具
// ---------------------------------------------------------------------------

/// 生成本进程 + 用例唯一的管道路径（`\\.\pipe\...`），编码成 NUL 结尾 UTF-16。
fn pipe_name(tag: &str) -> Vec<u16> {
    let name = format!(r"\\.\pipe\qlang-s4io-{}-{tag}", std::process::id());
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    wide.push(0);
    wide
}

/// 创建服务端管道实例（只允许写 → 客户端是读端）。
///
/// 实例创建后即处于监听状态：客户端 `CreateFileW` 连上之后
/// `ConnectNamedPipe` 才会返回（也可能先于它返回 `ERROR_PIPE_CONNECTED`）。
fn create_pipe(path: &[u16]) -> Handle {
    // SAFETY: path 是 NUL 结尾的 UTF-16；其余参数是常量。
    let handle = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            PIPE_ACCESS_OUTBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            0, // 字节模式 + 阻塞（服务端不需要 overlapped）
            1, // 单实例
            4096,
            4096,
            0,
            ptr::null_mut(),
        )
    };
    assert!(
        handle as isize != INVALID_HANDLE_VALUE,
        "CreateNamedPipeW 失败: {}",
        unsafe { GetLastError() }
    );
    handle
}

/// 起一个 OS 线程当管道服务端：等客户端连上、延迟 `delay`、写 `payload`、关闭。
///
/// 刻意用 OS 线程而不是 fiber：它模拟"外部设备在某时刻完成 I/O"，
/// 完成包到达的时机只取决于这个线程，测试才有确定性。
fn spawn_writer(server: Handle, payload: Vec<u8>, delay: Duration) -> std::thread::JoinHandle<()> {
    // 裸句柄不是 Send，转成 usize 跨线程传递（线程内再转回句柄）。
    let server = server as usize;
    std::thread::spawn(move || {
        let server = server as Handle;
        // SAFETY: 句柄来自 CreateNamedPipeW 且归本线程独占。
        let ok = unsafe { ConnectNamedPipe(server, ptr::null_mut()) };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            assert_eq!(
                error, ERROR_PIPE_CONNECTED,
                "ConnectNamedPipe 失败: {error}"
            );
        }
        std::thread::sleep(delay);
        let mut written: u32 = 0;
        // SAFETY: payload 在本次调用期间存活；句柄有效。
        let ok = unsafe {
            WriteFile(
                server,
                payload.as_ptr().cast::<c_void>(),
                payload.len() as u32,
                &mut written,
                ptr::null_mut(),
            )
        };
        assert_eq!(ok, 1, "管道写入失败: {}", unsafe { GetLastError() });
        // SAFETY: 写入完成，句柄归本线程独占。
        unsafe {
            DisconnectNamedPipe(server);
            CloseHandle(server);
        }
    })
}

// ---------------------------------------------------------------------------
// 读作业：fiber 通过 env 拿到指针，把结果写回主线程栈上的结构
// ---------------------------------------------------------------------------

/// 一次异步读的输入/输出。主线程在 `join` 返回后再读它，因此不需要同步原语。
struct ReadJob {
    file: *mut u8,
    buffer: [u8; 8],
    capacity: i64,
    result: i64,
    elapsed: Duration,
}

impl ReadJob {
    fn new(file: *mut u8, capacity: usize) -> Self {
        assert!(capacity <= 8, "读作业缓冲区最多 8 字节");
        Self {
            file,
            buffer: [0; 8],
            capacity: capacity as i64,
            result: i64::MIN,
            elapsed: Duration::ZERO,
        }
    }
}

/// fiber 入口：记录读耗时，并把结果写回 `ReadJob`（同时写进 out 槽）。
extern "C" fn read_job_thunk(env: *mut u8, out: *mut u8) {
    // env 是 spawn 拷贝的 8 字节负载：其内容是"指向 ReadJob 的裸指针"，
    // 与 tests/fiber.rs 的 spawn_with 约定一致。
    // SAFETY: 调用方保证 env 指向一个存活的 *mut ReadJob。
    let job = unsafe { *env.cast::<*mut ReadJob>() };
    // SAFETY: 主线程的栈帧在 join 返回前一直存活。
    let job = unsafe { &mut *job };
    let started = Instant::now();
    // SAFETY: file 来自 qlrt_io_open；buffer 容量为 capacity。
    let result = unsafe { qlrt_io_read(job.file, job.buffer.as_mut_ptr(), job.capacity) };
    job.elapsed = started.elapsed();
    job.result = result;
    if !out.is_null() {
        // SAFETY: out 是运行时按 out_size 预留的槽位（本测试 out_size = 0，通常为 null）。
        unsafe { out.cast::<i64>().write(result) };
    }
}

/// spawn 一个读作业 fiber（env 负载 = 指向 ReadJob 的指针）。
unsafe fn spawn_read_job(job: &ReadJob) -> *mut QlTask {
    let payload: *const ReadJob = job;
    let env = ptr::addr_of!(payload).cast::<u8>();
    // SAFETY: env 指向 8 字节指针值；ReadJob 在 join 返回前存活。
    unsafe {
        qlrt_task_spawn(
            read_job_thunk,
            env,
            std::mem::size_of::<*const ReadJob>(),
            0,
            0,
        )
    }
}

/// 临时文件路径（NUL 结尾 UTF-16），文件名带进程号与 tag，避免并行用例互相覆盖。
fn temp_file(tag: &str) -> (std::path::PathBuf, Vec<u16>) {
    let path = std::env::temp_dir().join(format!("qlang-s4io-{}-{tag}.txt", std::process::id()));
    let mut wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().collect();
    wide.push(0);
    (path, wide)
}

// ---------------------------------------------------------------------------
// 用例 1：真实在途读必须由完成包唤醒
// ---------------------------------------------------------------------------

#[test]
fn pending_read_is_woken_by_completion_packet() {
    assert_eq!(
        qlrt_io_backend(),
        1,
        "feature=reactor 的 Windows 构建必须使用 IOCP 后端"
    );
    let path = pipe_name("read");
    let server = create_pipe(&path);
    // 服务端 80ms 后才写：如果读是"假装异步"（同步阻塞读），耗时不会出现在 fiber 里，
    // 更关键的是下文 elapsed 会接近 0，测试即可抓到。
    let writer = spawn_writer(server, b"\x2a".to_vec(), Duration::from_millis(80));

    let file = unsafe { qlrt_io_open(path.as_ptr(), MODE_READ) };
    assert!(!file.is_null(), "打开管道客户端失败: {}", unsafe {
        GetLastError()
    });

    let job = ReadJob::new(file, 1);
    let task = unsafe { spawn_read_job(&job) };
    let started = Instant::now();
    unsafe { qlrt_task_join(task) };
    let total = started.elapsed();

    assert_eq!(job.result, 1, "应读回 1 字节，实际结果 {}", job.result);
    assert_eq!(job.buffer[0], 0x2a);
    assert!(
        job.elapsed >= Duration::from_millis(40),
        "读必须在 fiber 内真实挂起，实测耗时 {:?}",
        job.elapsed
    );
    assert!(
        total >= Duration::from_millis(40),
        "join 必须等完成包，实测总耗时 {:?}",
        total
    );
    assert_eq!(unsafe { qlrt_io_pending(file) }, 0, "完成后没有在途 I/O");
    assert_eq!(unsafe { qlrt_io_close(file) }, 0);
    writer.join().expect("管道服务端线程不应 panic");
}

// ---------------------------------------------------------------------------
// 用例 2：取消 → 被取消的读以 -2 完成
// ---------------------------------------------------------------------------

#[test]
fn cancel_completes_a_pending_read_as_cancelled() {
    let path = pipe_name("cancel");
    let server = create_pipe(&path);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let server = server as usize;
    let holder = std::thread::spawn(move || {
        let server = server as Handle;
        // 先告诉主线程"我要进 ConnectNamedPipe 了"，主线程再去打开客户端：
        // 否则客户端可能连上又立刻断开（主线程很快），ConnectNamedPipe 会拿到
        // ERROR_NO_DATA 而不是 ERROR_PIPE_CONNECTED。
        let _ = ready_tx.send(());
        // SAFETY: 句柄归本线程独占。
        let ok = unsafe { ConnectNamedPipe(server, ptr::null_mut()) };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            assert_eq!(
                error, ERROR_PIPE_CONNECTED,
                "ConnectNamedPipe 失败: {error}"
            );
        }
        // 一直不写：客户端的读会永远挂着，直到主线程发起取消。
        let _ = release_rx.recv_timeout(Duration::from_secs(10));
        // SAFETY: 本线程独占句柄。
        unsafe {
            DisconnectNamedPipe(server);
            CloseHandle(server);
        }
    });

    // 等服务端线程确实进入 ConnectNamedPipe 之后再打开客户端。
    ready_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("服务端线程没有就绪");
    let file = unsafe { qlrt_io_open(path.as_ptr(), MODE_READ) };
    assert!(!file.is_null(), "打开管道客户端失败: {}", unsafe {
        GetLastError()
    });
    let job = ReadJob::new(file, 4);
    let task = unsafe { spawn_read_job(&job) };

    // 让出若干次，直到 fiber 真的把 ReadFile 提交成在途 I/O（返回 ERROR_IO_PENDING）。
    let mut attempts = 0;
    while unsafe { qlrt_io_pending(file) } == 0 && attempts < 100 {
        unsafe { qlrt_task_yield() };
        attempts += 1;
    }
    assert_eq!(unsafe { qlrt_io_pending(file) }, 1, "读必须真的在途");

    assert_eq!(unsafe { qlrt_io_cancel(file) }, 0, "CancelIoEx 应成功");
    unsafe { qlrt_task_join(task) };
    assert_eq!(
        job.result, -2,
        "被取消的在途读必须以 RESULT_CANCELLED(-2) 完成，实际 {}",
        job.result
    );
    assert_eq!(unsafe { qlrt_io_pending(file) }, 0);
    assert_eq!(unsafe { qlrt_io_close(file) }, 0);
    let _ = release_tx.send(());
    holder.join().expect("管道服务端线程不应 panic");
}

// ---------------------------------------------------------------------------
// 用例 3：两个 fiber 同时阻塞在完成端口上，两个完成包都要被排空
// ---------------------------------------------------------------------------

#[test]
fn two_blocked_fibers_both_wake_from_completions() {
    let path_a = pipe_name("multi-a");
    let path_b = pipe_name("multi-b");
    let server_a = create_pipe(&path_a);
    let server_b = create_pipe(&path_b);
    let writer_a = spawn_writer(server_a, b"A".to_vec(), Duration::from_millis(100));
    let writer_b = spawn_writer(server_b, b"B".to_vec(), Duration::from_millis(100));

    let file_a = unsafe { qlrt_io_open(path_a.as_ptr(), MODE_READ) };
    let file_b = unsafe { qlrt_io_open(path_b.as_ptr(), MODE_READ) };
    assert!(!file_a.is_null() && !file_b.is_null(), "打开管道客户端失败");

    let job_a = ReadJob::new(file_a, 1);
    let job_b = ReadJob::new(file_b, 1);
    let task_a = unsafe { spawn_read_job(&job_a) };
    let task_b = unsafe { spawn_read_job(&job_b) };

    let started = Instant::now();
    // 两次 join 之间调度器必须能同时等两个在途 I/O；pump 要排空队列，
    // 否则第二个完成包会留到下一次等待，耗时叠加。
    unsafe { qlrt_task_join(task_a) };
    unsafe { qlrt_task_join(task_b) };
    let total = started.elapsed();

    assert_eq!(job_a.result, 1, "A 读结果 {}", job_a.result);
    assert_eq!(job_b.result, 1, "B 读结果 {}", job_b.result);
    assert_eq!(job_a.buffer[0], b'A');
    assert_eq!(job_b.buffer[0], b'B');
    assert!(
        job_a.elapsed >= Duration::from_millis(50) && job_b.elapsed >= Duration::from_millis(50),
        "两个读都应真实挂起：a={:?} b={:?}",
        job_a.elapsed,
        job_b.elapsed
    );
    assert!(
        total < Duration::from_millis(400),
        "两个完成包应被连续排空，不应串行等待超时，实测总耗时 {total:?}"
    );
    assert_eq!(unsafe { qlrt_io_close(file_a) }, 0);
    assert_eq!(unsafe { qlrt_io_close(file_b) }, 0);
    writer_a.join().expect("管道服务端 A 不应 panic");
    writer_b.join().expect("管道服务端 B 不应 panic");
}

// ---------------------------------------------------------------------------
// 用例 4：同步完成路径（本地文件）与 seek/size/flush/close 的组合
// ---------------------------------------------------------------------------

#[test]
fn file_round_trip_uses_the_synchronous_completion_path() {
    let (path, wide) = temp_file("roundtrip");
    let payload = b"hello iocp";

    let file = unsafe { qlrt_io_open(wide.as_ptr(), MODE_WRITE) };
    assert!(!file.is_null(), "创建文件失败: {}", unsafe {
        GetLastError()
    });
    let written = unsafe { qlrt_io_write(file, payload.as_ptr(), payload.len() as i64) };
    assert_eq!(written, payload.len() as i64);
    // 本地小写同步完成（FILE_SKIP_COMPLETION_PORT_ON_SUCCESS），不该有在途 I/O。
    assert_eq!(unsafe { qlrt_io_pending(file) }, 0);
    assert_eq!(unsafe { qlrt_io_size(file) }, payload.len() as i64);
    assert_eq!(unsafe { qlrt_io_flush(file) }, 0);
    // 位置已在末尾：异步读越过 EOF 在语义上是 0 字节，不是错误。
    let mut at_eof = [0u8; 4];
    assert_eq!(unsafe { qlrt_io_read(file, at_eof.as_mut_ptr(), 4) }, 0);
    assert_eq!(unsafe { qlrt_io_close(file) }, 0);

    let file = unsafe { qlrt_io_open(wide.as_ptr(), MODE_READ) };
    assert!(!file.is_null(), "重新打开失败: {}", unsafe {
        GetLastError()
    });
    let mut readback = [0u8; 16];
    assert_eq!(
        unsafe { qlrt_io_read(file, readback.as_mut_ptr(), readback.len() as i64) },
        payload.len() as i64
    );
    assert_eq!(&readback[..payload.len()], payload);
    // seek 到第 6 字节再读：验证运行时维护的 position 与读结果一致。
    assert_eq!(unsafe { qlrt_io_seek(file, 6, 0) }, 6);
    let mut tail = [0u8; 4];
    assert_eq!(unsafe { qlrt_io_read(file, tail.as_mut_ptr(), 4) }, 4);
    assert_eq!(&tail, b"iocp");
    assert_eq!(unsafe { qlrt_io_close(file) }, 0);
    let _ = std::fs::remove_file(path);
}

// ---------------------------------------------------------------------------
// 子进程探针：超时陷阱 / 坏句柄陷阱
// ---------------------------------------------------------------------------

/// 子进程探针入口：被父测试用 `--exact io_child_probe_entry` 启动。
///
/// 正常情况下直接返回（父进程里它也是一次"通过"的空测试）。
#[test]
fn io_child_probe_entry() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_none() {
        return;
    }
    let scenario = std::env::var("QL_RT_IO_CHILD").expect("io 探针场景");
    match scenario.as_str() {
        "timeout" => {
            // 客户端连上管道，服务端永不写：完成包永远不来。
            // 调度器在 QL_RT_IO_TIMEOUT_MS 之后必须给出可读陷阱，而不是永远睡下去。
            let path = pipe_name("timeout");
            let server = create_pipe(&path) as usize;
            std::thread::spawn(move || {
                let server = server as Handle;
                // SAFETY: 句柄归此线程独占。
                let _ = unsafe { ConnectNamedPipe(server, ptr::null_mut()) };
                std::thread::sleep(Duration::from_secs(5));
                // SAFETY: 同上。
                unsafe {
                    CloseHandle(server);
                }
            });
            let file = unsafe { qlrt_io_open(path.as_ptr(), MODE_READ) };
            assert!(!file.is_null(), "打开管道客户端失败: {}", unsafe {
                GetLastError()
            });
            let job = ReadJob::new(file, 4);
            let task = unsafe { spawn_read_job(&job) };
            unsafe { qlrt_task_join(task) };
            panic!("I/O 耐心超时陷阱没有触发");
        }
        "badhandle" => {
            // 伪造句柄：魔数不匹配必须是可读陷阱，而不是裸 UB。
            let mut fake = [0u8; 64];
            let mut buffer = [0u8; 4];
            let _ = unsafe { qlrt_io_read(fake.as_mut_ptr(), buffer.as_mut_ptr(), 4) };
            panic!("坏句柄陷阱没有触发");
        }
        other => panic!("未知 io 探针场景 {other}"),
    }
}

/// 父测试：驱动子进程探针，断言"非 0 退出 + stderr 含可读诊断"。
fn run_child_probe(extra_env: &[(&str, &str)], expect: &str) {
    let exe = std::env::current_exe().expect("测试二进制路径");
    let mut command = std::process::Command::new(exe);
    command
        .arg("--exact")
        .arg("io_child_probe_entry")
        .arg("--nocapture")
        .env("QL_RT_PROBE_CHILD", "1");
    for (key, value) in extra_env {
        command.env(key, value);
    }
    let output = command.output().expect("启动 io 子进程探针");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "子进程探针必须终止进程，status = {:?}, stderr = {stderr}",
        output.status
    );
    assert!(
        stderr.contains(expect),
        "诊断必须包含 {expect:?}，实际 stderr = {stderr}"
    );
}

#[test]
fn io_patience_timeout_traps_with_readable_diagnostics() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_some() {
        return;
    }
    // 120ms 的耐心：管道上永远没有完成包，调度器必须报告"没有在超时内收到完成包"。
    run_child_probe(
        &[
            ("QL_RT_IO_CHILD", "timeout"),
            ("QL_RT_IO_TIMEOUT_MS", "120"),
        ],
        "no completion packet arrived within",
    );
}

#[test]
fn invalid_file_handle_traps_with_readable_diagnostics() {
    if std::env::var_os("QL_RT_PROBE_CHILD").is_some() {
        return;
    }
    run_child_probe(
        &[("QL_RT_IO_CHILD", "badhandle")],
        "invalid file handle (magic mismatch)",
    );
}

// ---------------------------------------------------------------------------
// 大缓冲读：ABI v1.6 的受控 worker 路径
// ---------------------------------------------------------------------------
//
// 阈值默认 1 MiB（`WORKER_READ_THRESHOLD_ENV`），这里的用例都用一个大文件
// 一次性读满，保证 capacity 达到阈值、走 worker 而不是 inline 提交。
// 与管道用例不同：worker 读的是真实磁盘文件（第二个 OVERLAPPED 句柄 +
// SetFilePointerEx/ReadFile 同步读），完成后由受控 worker 池唤醒 fiber。

/// 大读用例的文件大小：超过默认 1 MiB 阈值（多 4 KiB，验证读满）。
const LARGE_READ_BYTES: usize = (1 << 20) + 4096;

/// 串行化「读 worker 计数前后差」的用例：计数是进程级全局量，并行会互相搅增量。
static WORKER_COUNTER_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_worker_counter() -> std::sync::MutexGuard<'static, ()> {
    WORKER_COUNTER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 一次大读的输入/输出。`buffer` 由父线程分配、join 前一直存活。
struct LargeReadJob {
    file: *mut u8,
    buffer: Vec<u8>,
    result: i64,
}

impl LargeReadJob {
    fn new(file: *mut u8, bytes: usize) -> Self {
        Self {
            file,
            buffer: vec![0u8; bytes],
            result: i64::MIN,
        }
    }
}

/// fiber 入口：把整块文件读进 `LargeReadJob::buffer`。
extern "C" fn large_read_job_thunk(env: *mut u8, _out: *mut u8) {
    // SAFETY: env 是 spawn 拷贝的 8 字节负载：指向一个存活的 *mut LargeReadJob。
    let job = unsafe { *env.cast::<*mut LargeReadJob>() };
    // SAFETY: 父线程在 join 返回前一直持有该作业。
    let job = unsafe { &mut *job };
    let capacity = job.buffer.len() as i64;
    // SAFETY: file 来自 qlrt_io_open；buffer 容量为 capacity。
    job.result = unsafe { qlrt_io_read(job.file, job.buffer.as_mut_ptr(), capacity) };
}

/// spawn 一个大读作业 fiber（env 负载 = 指向 LargeReadJob 的指针）。
unsafe fn spawn_large_read_job(job: &LargeReadJob) -> *mut QlTask {
    let payload: *const LargeReadJob = job;
    let env = ptr::addr_of!(payload).cast::<u8>();
    // SAFETY: env 指向 8 字节指针值；LargeReadJob 在 join 返回前存活。
    unsafe {
        qlrt_task_spawn(
            large_read_job_thunk,
            env,
            std::mem::size_of::<*const LargeReadJob>(),
            0,
            0,
        )
    }
}

/// 生成确定性的 1 MiB+ 文件内容（每字节 `index % 251`，便于定位偏移错误）。
fn large_file_content() -> Vec<u8> {
    (0..LARGE_READ_BYTES)
        .map(|index| (index % 251) as u8)
        .collect()
}

#[test]
fn large_read_on_disk_file_roundtrips_through_worker() {
    let _counter_guard = lock_worker_counter();
    let content = large_file_content();
    let (path, wide) = temp_file("large-read");
    std::fs::write(&path, &content).expect("写入大读测试文件");

    let file = unsafe { qlrt_io_open(wide.as_ptr(), MODE_READ) };
    assert!(!file.is_null(), "打开大读测试文件失败: {}", unsafe {
        GetLastError()
    });

    let before = qlrt_io_worker_reads();
    let job = LargeReadJob::new(file, LARGE_READ_BYTES);
    let task = unsafe { spawn_large_read_job(&job) };
    unsafe { qlrt_task_join(task) };

    assert_eq!(
        job.result, LARGE_READ_BYTES as i64,
        "大读应一次读满文件，实际结果 {}",
        job.result
    );
    assert_eq!(job.buffer, content, "大读内容必须与磁盘文件逐字节一致");
    assert_eq!(
        qlrt_io_worker_reads(),
        before + 1,
        "超过阈值的大读必须恰好投递一次 worker 作业"
    );
    assert_eq!(unsafe { qlrt_io_pending(file) }, 0, "完成后没有在途 I/O");
    assert_eq!(unsafe { qlrt_io_close(file) }, 0);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn concurrent_large_reads_are_served_by_the_bounded_pool() {
    let _counter_guard = lock_worker_counter();
    // 8 个并发大读：都必须正确完成，且 worker 池仍保持有界（2–4 个线程）。
    let content = large_file_content();
    let (path, wide) = temp_file("large-read-concurrent");
    std::fs::write(&path, &content).expect("写入并发大读测试文件");

    const WRITERS: usize = 8;
    let mut files = Vec::with_capacity(WRITERS);
    for _ in 0..WRITERS {
        let file = unsafe { qlrt_io_open(wide.as_ptr(), MODE_READ) };
        assert!(!file.is_null(), "打开并发大读句柄失败: {}", unsafe {
            GetLastError()
        });
        files.push(file);
    }

    let before = qlrt_io_worker_reads();
    // 池在第一个作业投递时惰性创建；先取一次，后面用它证明大读不会把池撑大。
    // SAFETY: 查询受控 worker 池的线程数是纯读取，无前置条件。
    let workers_before = unsafe { qlrt_thread_workers() };
    let jobs: Vec<LargeReadJob> = files
        .iter()
        .map(|file| LargeReadJob::new(*file, LARGE_READ_BYTES))
        .collect();
    let tasks: Vec<*mut QlTask> = jobs
        .iter()
        .map(|job| unsafe { spawn_large_read_job(job) })
        .collect();
    for task in tasks {
        unsafe { qlrt_task_join(task) };
    }

    for (index, job) in jobs.iter().enumerate() {
        assert_eq!(
            job.result, LARGE_READ_BYTES as i64,
            "并发大读 #{index} 应读满，实际结果 {}",
            job.result
        );
        assert_eq!(job.buffer, content, "并发大读 #{index} 内容必须一致");
    }
    assert_eq!(
        qlrt_io_worker_reads(),
        before + WRITERS as u64,
        "8 个大读必须各投递一次 worker 作业"
    );
    // SAFETY: 查询受控 worker 池的线程数是纯读取，无前置条件。
    let workers = unsafe { qlrt_thread_workers() };
    assert!(
        (2..=4).contains(&workers),
        "受控 worker 池必须有界（2–4 个线程），实际 {workers}"
    );
    assert_eq!(
        workers, workers_before,
        "大读复用既有池，不得为读单开线程（池大小必须不变）"
    );
    assert!(
        WRITERS > workers,
        "8 个并发大读 > {workers} 个 worker：多出来的作业应在队列里积压排队，而不是丢件"
    );
    for file in &files {
        assert_eq!(unsafe { qlrt_io_pending(*file) }, 0, "完成后没有在途 I/O");
        assert_eq!(unsafe { qlrt_io_close(*file) }, 0);
    }

    let _ = std::fs::remove_file(&path);
}
