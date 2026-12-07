// 160：大缓冲 AsyncFile 读走受控 worker 池（ABI v1.6）。
//
// `qlrt_io_read` 的 capacity 达到 `qlrt_io_worker_threshold()`（默认 1 MiB）时，
// 运行时不把同步 ReadFile 挂进 owner 线程：它把读投给既有的受控阻塞 worker 池
// （2–4 线程、有界队列），调用 fiber park 到完成再被唤醒。小缓冲仍走原来
// inline 提交到 IOCP 的路径，语义不变。
//
// 单文件示例模式 import 不了 stdlib，所以这里直接内联 `std.io` 的 ABI 形状：
// 文件路径是 NUL 结尾的 UTF-16，句柄是运行时不透明指针，`String` 的布局是
// `{ *const U8, Int }`（与 stdlib 逐字段一致）。这样示例钉住的正是 v1.6 新增的
// 两个符号本身：`qlrt_io_worker_threshold`（路由阈值）与 `qlrt_io_worker_reads`
// （worker 大读投递计数）。
//
// 退出码：42 成功；每一条失败断言一个独立退出码（60–69 = 文件/ABI 失败，
// 70–79 = 路由断言失败）。

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8) -> Void;
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8;
    fn remove(path: *const U8) -> Int;
    fn qlrt_io_open(path: *const U16, mode: Int) -> *mut U8;
    fn qlrt_io_write(file: *mut U8, buffer: *const U8, bytes: Int) -> Int;
    fn qlrt_io_read(file: *mut U8, buffer: *mut U8, capacity: Int) -> Int;
    fn qlrt_io_close(file: *mut U8) -> Int;
    fn qlrt_io_backend() -> Int;
    fn qlrt_io_worker_threshold() -> Int;
    fn qlrt_io_worker_reads() -> Int;
}

// 运行时 `MODE_READ` / `MODE_WRITE` / `MODE_APPEND` 的编码。
const MODE_READ: Int = 0
const MODE_WRITE: Int = 1

// 默认大读阈值 1 MiB（ABI v1.6）；文件写 1.5 MiB，确保一次读达到阈值。
const DEFAULT_THRESHOLD: Int = 1048576
const TOTAL_BYTES: Int = 1572864

// `String` 的 ABI 布局：前 8 字节是字节指针，接下来 8 字节是长度。
fn address_of(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

fn reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    return malloc(1)
}

/// 把 ASCII 路径变成 NUL 结尾的 UTF-16 串；调用方负责 free。
fn wide_path(text: String) -> *mut U16 {
    let bytes = width_of(text)
    let buffer: *mut U16 = malloc((bytes + 1) * 2) as *mut U16
    var index = 0
    while index < bytes {
        let cursor: *const U8 = unsafe { address_of(text) + index }
        let byte: U8 = unsafe { *cursor }
        let slot: *mut U16 = unsafe { buffer + index }
        unsafe { *slot = byte as U16 }
        index = index + 1
    }
    let stop: *mut U16 = unsafe { buffer + bytes }
    unsafe { *stop = 0 as U16 }
    return buffer
}

/// 把 ASCII 路径变成 NUL 结尾的窄串（给 C 的 `remove`）；调用方负责 free。
fn narrow_path(text: String) -> *mut U8 {
    let bytes = width_of(text)
    let buffer: *mut U8 = reserve(bytes + 1)
    if bytes > 0 {
        memcpy(buffer, address_of(text), bytes)
    }
    let stop: *mut U8 = unsafe { buffer + bytes }
    unsafe { *stop = 0; }
    return buffer
}

fn fill_pattern(buffer: *mut U8) {
    var index = 0
    while index < TOTAL_BYTES {
        let slot: *mut U8 = unsafe { buffer + index }
        unsafe { *slot = (index % 251) as U8 }
        index = index + 1
    }
}

fn pattern_at(index: Int) -> Int {
    return index % 251
}

fn main() -> Int {
    let empty: *mut U8 = none
    let path = "target/ql-example-160.tmp"
    let wide = wide_path(path)
    let payload: *mut U8 = reserve(TOTAL_BYTES)
    let echo: *mut U8 = reserve(TOTAL_BYTES)
    fill_pattern(payload)

    let writer = unsafe { qlrt_io_open(wide, MODE_WRITE) }
    if writer == empty {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 60
    }
    let written = unsafe { qlrt_io_write(writer, payload, TOTAL_BYTES) }
    let closed = unsafe { qlrt_io_close(writer) }
    if written != TOTAL_BYTES || closed != 0 {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 61
    }

    let reader = unsafe { qlrt_io_open(wide, MODE_READ) }
    if reader == empty {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 62
    }
    // 后端 1 = IOCP reactor（Windows）：大读必须走 worker；同步兜底后端没有
    // worker 路径，计数保持 0，但读的内容与长度仍然必须正确。
    let backend = unsafe { qlrt_io_backend() }
    let threshold = unsafe { qlrt_io_worker_threshold() }
    if backend == 1 && threshold != DEFAULT_THRESHOLD {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 70
    }
    let before = unsafe { qlrt_io_worker_reads() }
    let taken = unsafe { qlrt_io_read(reader, echo, TOTAL_BYTES) }
    let after = unsafe { qlrt_io_worker_reads() }
    let reader_closed = unsafe { qlrt_io_close(reader) }
    if taken != TOTAL_BYTES || reader_closed != 0 {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 63
    }
    if backend == 1 && after != before + 1 {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 71
    }
    if backend != 1 && after != before {
        free(wide as *mut U8)
        free(payload)
        free(echo)
        return 72
    }

    var index = 0
    while index < TOTAL_BYTES {
        let source: *const U8 = unsafe { payload + index }
        let target: *const U8 = unsafe { echo + index }
        let expected: U8 = unsafe { *source }
        let actual: U8 = unsafe { *target }
        if (actual as Int) != pattern_at(index) || expected != actual {
            free(wide as *mut U8)
            free(payload)
            free(echo)
            return 64
        }
        index = index + 1
    }

    let narrow = narrow_path(path)
    let _removed = unsafe { remove(narrow) }
    free(narrow)
    free(wide as *mut U8)
    free(payload)
    free(echo)
    return 42
}
