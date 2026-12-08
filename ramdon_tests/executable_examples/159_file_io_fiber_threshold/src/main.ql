// `159_file_io_fiber_threshold`: S4.5 —— 旧 `std.io.File` 的协作式大 IO。
//
// 单次 `read` / `write` 达到 64 KiB 阈值时，调用交给受控阻塞池，fiber 在
// join 处让出；小于阈值的请求留在调用 fiber 上同步执行。两条路径的返回语义
// 必须逐字节一致：容量边界（64 KiB / 64 KiB - 1）、池化 EOF、fclose 刷盘、
// 以及八个 fiber 同时做池化大读都在这里验证。
//
// 退出码就是全部结果通道：42 = 通过，其余编号定位失败步骤；`?` 传播出来的
// 公共错误码统一反着减（100 - code），和成功码 42 分得开。

use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.SeekFrom as SeekFrom
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.open as open_file
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.io.write_file as write_file
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.result.Result as Result
use std.string.String.{concat, len}

const STATUS_OK: Int = 42
/// `std.io` 的池化阈值：单次请求 >= 它才进受控池，小于它同步执行。
const POOL_MIN_BYTES: Int = 65536
/// 大读缓冲：远大于阈值，主文件的 512 KiB 只需两次池化读。
const BIG_READ: Int = 262144
/// 小读：小于阈值，留在调用 fiber 上。
const SMALL_READ: Int = 4096
/// 每个 fiber 读的文件大小：2 × 64 KiB，写入侧同样过阈值。
const FIBER_BYTES: Int = 131072
/// 并发 fiber 数量：正好覆盖受控池的 worker 上限。
const FIBERS: Int = 8

/// 临时文件落在 `target/` 下：顶层 `target/` 在任何层都被 .gitignore 忽略，
/// 所以不管 `ql run` 的工作目录是仓库根还是示例包目录，都不会污染版本树。
fn base_dir() -> String {
    return "target/executable-examples/159-file-io-fiber"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

/// 64 字节的确定性行：64 × 16 = 1 KiB 块，1 KiB × 64 = 64 KiB 块。
fn line() -> String {
    return "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
}

fn block() -> String {
    var text: String = ""
    var index: Int = 0
    while index < 16 {
        text = text.concat(line())
        index = index + 1
    }
    return text
}

fn chunk() -> String {
    var text: String = ""
    var index: Int = 0
    while index < 64 {
        text = text.concat(block())
        index = index + 1
    }
    return text
}

fn discard(path: String) {
    let ignored: Result[Void, IoError] = remove_file(path)
}

/// 池化大读：每次请求都是 `BIG_READ`（>= 阈值），读到 EOF 为止。
fn read_oneshot(path: String, expected: Int) -> Result[Int, IoError] {
    let file: File = open_file(path, OpenMode.Read)?
    let buffer: *mut U8 = alloc_bytes(BIG_READ)
    var total: Int = 0
    var done: Bool = false
    while done == false {
        let taken: Int = file.read(buffer, BIG_READ)?
        if taken == 0 {
            done = true
        } else {
            total = total + taken
        }
    }
    let released: Int = release_bytes(buffer)
    // 不写 `close`：读句柄在函数出口随 `File` 的析构关闭（析构与
    // `close` 走同一条 `release_record`），这里不需要关闭状态。
    if total != expected {
        return Result.Err(IoError.Read)
    }
    return Result.Ok(total)
}

fn read_slot(slot: Int) -> Result[Int, IoError] {
    return read_oneshot(file_path(slot_name(slot)), FIBER_BYTES)
}

fn slot_name(slot: Int) -> String {
    return match slot {
        0 => "fiber-0.bin",
        1 => "fiber-1.bin",
        2 => "fiber-2.bin",
        3 => "fiber-3.bin",
        4 => "fiber-4.bin",
        5 => "fiber-5.bin",
        6 => "fiber-6.bin",
        7 => "fiber-7.bin",
        _ => "fiber-0.bin",
    }
}

fn read_slot_0() -> Int {
    return read_score(0)
}

fn read_slot_1() -> Int {
    return read_score(1)
}

fn read_slot_2() -> Int {
    return read_score(2)
}

fn read_slot_3() -> Int {
    return read_score(3)
}

fn read_slot_4() -> Int {
    return read_score(4)
}

fn read_slot_5() -> Int {
    return read_score(5)
}

fn read_slot_6() -> Int {
    return read_score(6)
}

fn read_slot_7() -> Int {
    return read_score(7)
}

/// fiber 的返回值只能是 Int，所以失败折成负数（-公共码），由调用方统一判。
fn read_score(slot: Int) -> Int {
    let outcome: Result[Int, IoError] = read_slot(slot)
    return match outcome {
        Result.Ok(bytes) => bytes,
        Result.Err(reason) => 0 - reason.code(),
    }
}

fn run() -> Result[Int, IoError] {
    let ignored_target = create_dir("target")
    let ignored_examples = create_dir("target/executable-examples")
    let ignored_base = create_dir(base_dir())
    discard(file_path("main.bin"))
    discard(file_path("big.bin"))
    var slot: Int = 0
    while slot < FIBERS {
        discard(file_path(slot_name(slot)))
        slot = slot + 1
    }

    // 1. 写入侧过阈值：单次 64 KiB 的 write 进池，close 等于 fclose + 刷盘。
    let payload: String = chunk()
    let written: Int = write_file(file_path("main.bin"), payload)?
    if written != POOL_MIN_BYTES {
        return Result.Ok(11)
    }

    // 2. 读回：`read_file` 的容量是 size + 1（也过阈值），内容必须原样。
    let back: String = read_file(file_path("main.bin"))?
    if back.len() != POOL_MIN_BYTES {
        return Result.Ok(12)
    }
    if back != payload {
        return Result.Ok(13)
    }
    let ignored_back = free_string(back)
    let ignored_payload = free_string(payload)

    // 3. 512 KiB 主文件：逐块池化写，close 后再做池化大读。
    let sink: File = open_file(file_path("big.bin"), OpenMode.Write)?
    var blocks: Int = 0
    var sunk: Int = 0
    while blocks < 8 {
        let piece: String = chunk()
        let put: Int = sink.write(piece)?
        sunk = sunk + put
        blocks = blocks + 1
    }
    // 显式关闭（不能省）：下一步要在同一路径重新 `open` 读回，写句柄的
    // CRT 缓冲必须先刷盘并 `fclose`；读、写两个句柄允许并存，但没刷下去
    // 的字节新句柄看不见。析构也能刷，但那样要等 `run` 返回，读回就晚了。
    let ignored_sink = sink.close()?
    if sunk != 8 * POOL_MIN_BYTES {
        return Result.Ok(14)
    }
    let source: File = open_file(file_path("big.bin"), OpenMode.Read)?
    let buffer: *mut U8 = alloc_bytes(BIG_READ)
    var total: Int = 0
    var done: Bool = false
    while done == false {
        let taken: Int = source.read(buffer, BIG_READ)?
        if taken == 0 {
            done = true
        } else {
            total = total + taken
        }
    }
    if total != 8 * POOL_MIN_BYTES {
        return Result.Ok(15)
    }

    // 4. 容量边界：恰好等于阈值走池，小一字节回落同步，结果都要对上。
    let origin: Int = source.seek(0, SeekFrom.Start)?
    if origin != 0 {
        return Result.Ok(16)
    }
    let pooled: Int = source.read(buffer, POOL_MIN_BYTES)?
    if pooled != POOL_MIN_BYTES {
        return Result.Ok(17)
    }
    let sync_path: Int = source.read(buffer, POOL_MIN_BYTES - 1)?
    if sync_path != POOL_MIN_BYTES - 1 {
        return Result.Ok(18)
    }
    let small: Int = source.read(buffer, SMALL_READ)?
    if small != SMALL_READ {
        return Result.Ok(19)
    }
    // 池化读和同步读推进的是同一个 FILE* 位置，游标必须连续。
    let cursor: Int = source.seek(0, SeekFrom.Current)?
    if cursor != POOL_MIN_BYTES + POOL_MIN_BYTES - 1 + SMALL_READ {
        return Result.Ok(20)
    }
    let ignored_released = release_bytes(buffer)
    // 显式关闭（不能省）：`run` 末尾要用 `remove_file` 清掉 big.bin；
    // Windows 上仍有未 `fclose` 的句柄时删除会拿共享冲突（CRT 打开不带
    // FILE_SHARE_DELETE），等到 `run` 返回再让析构关会让收尾清理失败。
    let ignored_source = source.close()?

    // 5. 八个 fiber 并发做池化大读：作业在池里排队，fiber 在 join 处让出。
    var filled: Int = 0
    while filled < FIBERS {
        let content: String = chunk().concat(chunk())
        let put: Int = write_file(file_path(slot_name(filled)), content)?
        if put != FIBER_BYTES {
            return Result.Ok(21)
        }
        let ignored_content = free_string(content)
        filled = filled + 1
    }
    let first = go read_slot_0()
    let second = go read_slot_1()
    let third = go read_slot_2()
    let fourth = go read_slot_3()
    let fifth = go read_slot_4()
    let sixth = go read_slot_5()
    let seventh = go read_slot_6()
    let eighth = go read_slot_7()
    let score_0: Int = first.join()
    let score_1: Int = second.join()
    let score_2: Int = third.join()
    let score_3: Int = fourth.join()
    let score_4: Int = fifth.join()
    let score_5: Int = sixth.join()
    let score_6: Int = seventh.join()
    let score_7: Int = eighth.join()
    var failures: Int = 0
    if score_0 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_1 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_2 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_3 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_4 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_5 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_6 != FIBER_BYTES {
        failures = failures + 1
    }
    if score_7 != FIBER_BYTES {
        failures = failures + 1
    }
    if failures != 0 {
        return Result.Ok(22)
    }

    // 收尾：清掉临时文件与目录，确认不留痕迹。
    discard(file_path("main.bin"))
    discard(file_path("big.bin"))
    var removed: Int = 0
    while removed < FIBERS {
        discard(file_path(slot_name(removed)))
        removed = removed + 1
    }
    if source_is_clean() == false {
        return Result.Ok(23)
    }
    let ignored_removed = remove_dir(base_dir())
    return Result.Ok(STATUS_OK)
}

/// 收尾校验：所有临时文件都不在了，才算真正清理干净。
fn source_is_clean() -> Bool {
    let absent: Bool = exists(file_path("main.bin")) == false
    let absent_big: Bool = exists(file_path("big.bin")) == false
    let absent_0: Bool = exists(file_path(slot_name(0))) == false
    let absent_7: Bool = exists(file_path(slot_name(7))) == false
    return absent && absent_big && absent_0 && absent_7
}

fn main() -> Int {
    let outcome: Result[Int, IoError] = run()
    return match outcome {
        Result.Ok(code) => code,
        // 公共错误码 1..11 反着减到 89..99，和成功码 42 分得开。
        Result.Err(reason) => 100 - reason.code(),
    }
}
