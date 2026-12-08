// `scope_drop.ql`: pin `std.io.File`'s scope-exit lifetime at the stdlib layer.
//
// `impl Drop for File` closes the handle when the owning scope ends, so an
// unclosed writer must neither lose data nor close twice. The two cases below
// are the library-side counterpart of `ramdon_tests/executable_examples/188_
// file_scope_drop_flush` and `189_file_drop_releases_handle`:
//
// A. Write 10000 bytes and return without calling `close`; a fresh `read_file`
//    must see exactly 10000 bytes, every byte matching the expected pattern.
//    10000 is not a multiple of the 4096 stdio block, so the tail stays in the
//    CRT write buffer until the destructor's `fclose` flushes it.
// B. Move a live write handle into a callee and let that callee's scope end,
//    then reopen the same path and remove it. On Windows a `fopen` handle does
//    not share delete, so `remove_file` succeeding after both scopes are gone
//    proves each handle was closed exactly once (a leaked handle fails the
//    remove; a double `fclose` is undefined behaviour and fails the run).
//
// The fixture lives in the package's own `target/` tree (`ql test` runs with
// the package directory as cwd) and is removed again, so the repository stays
// clean.
use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.open as open_file
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.string.String.{len, byte_at, repeat}

/// 10000 = 5 * 2000: the payload repeats "abcde", so the byte at `index` is
/// `expected_byte(index)`. Deliberately not a multiple of 4096.
fn payload_size() -> Int {
    return 10000
}

fn base_dir() -> String {
    return "target/ql/io-scope-drop"
}

fn file_path(name: String) -> String {
    return join_path(base_dir(), name)
}

fn reason_code(reason: IoError) -> Int {
    return reason.code()
}

/// Every helper returns 0 on success and a positive value on failure, so `main`
/// can sum the statuses: a zero exit code means every check passed.
fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn int_status(result: Result[Int, IoError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 1 + reason_code(reason),
    }
}

fn void_status(result: Result[Void, IoError]) -> Int {
    return match result {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 1 + reason_code(reason),
    }
}

/// The payload byte at `index`: "abcde" has period 5, 'a' is 97.
fn expected_byte(index: Int) -> Int {
    return 97 + index % 5
}

/// Case A: write 10000 bytes and leave the scope without `close`.
fn write_unclosed(path: String) -> Result[Int, IoError] {
    let file: File = open_file(path, OpenMode.Write)?
    let contents: String = "abcde".repeat(2000)
    let written: Int = file.write(contents)?
    let ignored: Int = free_string(contents)
    // `file` is still live here: its destructor runs on this function's exit
    // and is the only close, so the tail byte must still reach the disk.
    return Result.Ok(written)
}

/// Read the payload back after `write_unclosed` returned; checks the exact
/// length and every byte, plus the 4095/4096 block boundary explicitly.
fn flush_case() -> Result[Int, IoError] {
    let path: String = file_path("payload.bin")
    let written: Int = write_unclosed(path)?
    let loaded: String = read_file(path)?
    let size: Int = loaded.len()
    var index: Int = 0
    var mismatched: Int = 0
    while index < size {
        let actual: Int = unwrap_or(loaded.byte_at(index), 0 - 1)
        if actual != expected_byte(index) {
            mismatched = mismatched + 1
        }
        index = index + 1
    }
    let block_end: Int = unwrap_or(loaded.byte_at(4095), 0 - 1)
    let block_start: Int = unwrap_or(loaded.byte_at(4096), 0 - 1)
    let ignored: Int = free_string(loaded)
    var score: Int = check_int(written, payload_size())
    score = score + check_int(size, payload_size())
    score = score + check_int(mismatched, 0)
    score = score + check_int(block_end, expected_byte(4095))
    score = score + check_int(block_start, expected_byte(4096))
    return Result.Ok(score)
}

/// Takes a live handle by value: the callee's scope now owns it, so the
/// destructor must close the single handle when this function returns.
fn consume_handle(file: File) -> Int {
    if file.is_open() {
        return 0
    }
    return 1
}

/// Case B, step 1: write without `close` and hand the handle to a callee.
fn write_handoff(path: String) -> Result[Int, IoError] {
    let file: File = open_file(path, OpenMode.Write)?
    let written: Int = file.write("handoff")?
    let alive: Int = consume_handle(file)
    if alive != 0 {
        return Result.Err(IoError.Write)
    }
    return Result.Ok(written)
}

/// Case B, step 2: reopen the path after the write handle's destructor ran.
fn read_handoff(path: String) -> Result[Int, IoError] {
    let reader: File = open_file(path, OpenMode.Read)?
    // Destructor closes the read handle on exit.
    return reader.size()
}

/// Case B: move, drop, reopen, then remove - all on the same path.
fn handoff_case() -> Result[Int, IoError] {
    let path: String = file_path("handoff.bin")
    let written: Int = write_handoff(path)?
    let reopened: Int = read_handoff(path)?
    let removed: Result[Void, IoError] = remove_file(path)
    let gone: Int = check_bool(exists(path), false)
    var score: Int = check_int(written, 7)
    score = score + check_int(reopened, 7)
    score = score + void_status(removed)
    score = score + gone
    return Result.Ok(score)
}

fn main() -> Int {
    let ignored_target: Result[Void, IoError] = create_dir("target")
    let ignored_ql: Result[Void, IoError] = create_dir("target/ql")
    // An interrupted earlier run may leave files behind; `remove_dir` only
    // removes empty directories, so clear the files first.
    let stale_payload: Result[Void, IoError] = remove_file(file_path("payload.bin"))
    let stale_handoff: Result[Void, IoError] = remove_file(file_path("handoff.bin"))
    let stale_base: Result[Void, IoError] = remove_dir(base_dir())
    let started: Result[Void, IoError] = create_dir(base_dir())
    let start_status: Int = void_status(started)
    if start_status != 0 {
        return start_status
    }
    let flush_status: Int = int_status(flush_case())
    // Both handles are gone, so the payload must be removable and gone.
    let payload_removed: Result[Void, IoError] = remove_file(file_path("payload.bin"))
    let payload_gone: Int = check_bool(exists(file_path("payload.bin")), false)
    let handoff_status: Int = int_status(handoff_case())
    let ignored_cleanup: Result[Void, IoError] = remove_dir(base_dir())
    return flush_status + void_status(payload_removed) + payload_gone + handoff_status
}
