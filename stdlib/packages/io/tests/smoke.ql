use std.io.AsyncFile as AsyncFile
use std.io.File as File
use std.io.IoError as IoError
use std.io.OpenMode as OpenMode
use std.io.SeekFrom as SeekFrom
use std.io.async_backend as async_backend
use std.io.async_open as async_open
use std.io.async_read_file as async_read_file
use std.io.async_write_file as async_write_file
use std.io.close_file as close_file
use std.io.create_dir as create_dir
use std.io.exists as exists
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.open as open
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.io.rename_file as rename_file
use std.io.write_file as write_file
use std.option.Option as Option
use std.result.Result as Result
use std.string.String.{len, byte_at}

// Every test writes under `target/ql/io-smoke`, which is inside the package's
// own `target/`, so the smoke run leaves nothing behind in the repository and
// needs no writable location beyond the build tree.
fn base_dir() -> String {
    return "target/ql/io-smoke"
}

/// The number a failing operation reports. The public face reports a `Result`
/// whose `Err` names the operation; the cases below compare numbers so that a
/// failure says *which* step broke, which `-1` could not. Since 2026-12-06 the
/// enum itself owns that number (`IoError.code()`), so the oracle here delegates
/// and `code_status` below pins the public table instead of duplicating it.
fn reason_code(reason: IoError) -> Int {
    return reason.code()
}

/// 公共码表断言：`code()` 的数值是对外承诺的一部分（退出码/日志/跨语言），
/// 所以每个变体都钉在字面值上——改数值必须同时改这里和错误契约文档。
fn code_status() -> Int {
    // 变体构造表达式不能直接当方法接收者（LLVM 后端限制），先绑到局部变量。
    let open = IoError.Open
    let read = IoError.Read
    let write = IoError.Write
    let seek = IoError.Seek
    let close = IoError.Close
    let remove = IoError.Remove
    let rename = IoError.Rename
    let create_dir = IoError.CreateDir
    let remove_dir = IoError.RemoveDir
    let alloc = IoError.Alloc
    return check_int(open.code(), 1)
        + check_int(read.code(), 2)
        + check_int(write.code(), 3)
        + check_int(seek.code(), 4)
        + check_int(close.code(), 5)
        + check_int(remove.code(), 6)
        + check_int(rename.code(), 7)
        + check_int(create_dir.code(), 8)
        + check_int(remove_dir.code(), 9)
        + check_int(alloc.code(), 10)
}

/// The status a caller sees: the completed operation's value, or the failing
/// operation's negated number. This is the one place the retired `-1` spelling
/// survives, and only as an assertion convention inside this test.
fn int_status(result: Result[Int, IoError]) -> Int {
    return match result {
        Result.Ok(inner) => inner,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

/// The failing operation's number, `0` when the operation completed. The four
/// actions that answer nothing on success (`remove_file` / `rename_file` /
/// `create_dir` / `remove_dir`) carry `Void`, so their `Ok` arm has no
/// number to hand back.
fn void_status(result: Result[Void, IoError]) -> Int {
    return match result {
        Result.Ok(unit) => 0,
        Result.Err(reason) => 0 - reason_code(reason),
    }
}

/// The failing operation's number, `0` when the operation completed.
fn text_error_code(result: Result[String, IoError]) -> Int {
    return match result {
        Result.Ok(inner) => 0,
        Result.Err(reason) => reason_code(reason),
    }
}

/// The failing operation's number, `0` when the `open` succeeded.
fn file_error_code(result: Result[File, IoError]) -> Int {
    return match result {
        Result.Ok(_) => 0,
        Result.Err(reason) => reason_code(reason),
    }
}

/// Every case owns the same scratch directory and must be runnable in any order,
/// so each one clears what a previous case may have left and then creates it.
/// `remove_dir` reports `Err(IoError.RemoveDir)` for a directory that is not
/// there, which is the normal case for the first test to run; only the
/// following `create_dir` is an assertion, so it is the only one written with
/// `?`.
fn start_dir() -> Result[Int, IoError] {
    let inner = join_path(base_dir(), "inner")
    let stale_inner: Result[Void, IoError] = remove_dir(inner)
    let stale_base: Result[Void, IoError] = remove_dir(base_dir())
    create_dir(base_dir())?
    return Result.Ok(0)
}

fn file_path(name: String) -> String {
    let joined = join_path(base_dir(), name)
    return joined
}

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

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

/// Byte access goes through `String` itself: `extend String` supplies `len` and
/// `byte_at`, so a case that wants a byte count or one byte reads it here
/// rather than off the record. `byte_at` reports a miss as `Option`; every
/// index below is a literal inside the string, so a miss is a broken case and
/// `-1` makes it visible instead of silently reusing a neighbour's byte.
fn expect_byte(text: String, index: Int) -> Int {
    return match text.byte_at(index) {
        Option.Some(value) => value as Int,
        Option.None => 0 - 1,
    }
}

/// `join_path` is the only `String` concatenation the package offers, so its
/// separator handling is checked directly rather than through a file.
///
/// Defect fixed here: the child's leading separators used to be copied
/// verbatim (`"a"` + `"/b"` gave `"a//b"`) and an empty child used to get
/// a separator appended (`"a"` + `""` gave `"a/"`, a directory that need not
/// exist). Both sides are normalised now, and `join_path` is the one entry
/// point in the package that cannot fail — it reports a failed allocation as the
/// empty string, which `free_string` skips.
fn join_status() -> Int {
    let plain = join_path("a", "b")
    let trailing = join_path("a/", "b")
    let backslash = join_path("a\\\\\\\\", "b")
    let leading = join_path("", "b")
    let empty_child = join_path("a", "")
    let empty_parent_child = join_path("", "")
    let child_leading = join_path("a", "/b")
    let child_leading_run = join_path("a", "///b")
    let child_leading_with_trailing = join_path("a/", "/b")
    let deep = join_path("target/ql/io-smoke", "inner/file.txt")
    // Four cases the rewrite newly risks: the child being nothing but
    // separators, an empty parent with a leading separator, a parent whose
    // separator is a backslash with a child that starts with one, and a lone
    // separator as the whole parent.
    let child_all_separators = join_path("a", "///")
    let empty_parent_leading = join_path("", "/b")
    let backslash_parent_child = join_path("a\\", "/b")
    let lone_separator_parent = join_path("/", "b")
    let trailing_backslash_parent = join_path("a\\", "b")
    let plain_same = plain == "a/b"
    let trailing_same = trailing == "a/b"
    let backslash_same = backslash == "a\\\\\\\\b"
    let leading_same = leading == "b"
    let empty_child_same = empty_child == "a"
    let empty_parent_child_same = empty_parent_child == ""
    let child_leading_same = child_leading == "a/b"
    let child_leading_run_same = child_leading_run == "a/b"
    let child_leading_with_trailing_same = child_leading_with_trailing == "a/b"
    let deep_same = deep == "target/ql/io-smoke/inner/file.txt"
    let child_all_separators_same = child_all_separators == "a"
    let empty_parent_leading_same = empty_parent_leading == "b"
    let backslash_parent_child_same = backslash_parent_child == "a\\b"
    let lone_separator_parent_same = lone_separator_parent == "/b"
    let trailing_backslash_parent_same = trailing_backslash_parent == "a\\b"
    let released_a = free_string(plain)
    let released_b = free_string(trailing)
    let released_c = free_string(leading)
    let released_d = free_string(deep)
    let released_e = free_string(backslash)
    let released_f = free_string(empty_child)
    let released_g = free_string(empty_parent_child)
    let released_h = free_string(child_leading)
    let released_i = free_string(child_leading_run)
    let released_j = free_string(child_leading_with_trailing)
    let released_k = free_string(child_all_separators)
    let released_l = free_string(empty_parent_leading)
    let released_m = free_string(backslash_parent_child)
    let released_n = free_string(lone_separator_parent)
    let released_o = free_string(trailing_backslash_parent)
    return sum_statuses([
        check_bool(plain_same, true),
        check_bool(trailing_same, true),
        check_bool(backslash_same, true),
        check_bool(leading_same, true),
        check_bool(empty_child_same, true),
        check_bool(empty_parent_child_same, true),
        check_bool(child_leading_same, true),
        check_bool(child_leading_run_same, true),
        check_bool(child_leading_with_trailing_same, true),
        check_bool(deep_same, true),
        check_bool(child_all_separators_same, true),
        check_bool(empty_parent_leading_same, true),
        check_bool(backslash_parent_child_same, true),
        check_bool(lone_separator_parent_same, true),
        check_bool(trailing_backslash_parent_same, true),
        check_int(released_a, 0),
        check_int(released_b, 0),
        check_int(released_c, 0),
        check_int(released_d, 0),
        check_int(released_e, 0),
        check_int(released_f, 0),
        check_int(released_g, 0),
        check_int(released_h, 0),
        check_int(released_i, 0),
        check_int(released_j, 0),
        check_int(released_k, 0),
        check_int(released_l, 0),
        check_int(released_m, 0),
        check_int(released_n, 0),
        check_int(released_o, 0),
    ])
}

/// The handle API end to end: open for writing, write twice, close, reopen for
/// reading, size, read back, seek back to the start, read again, close. This is
/// the shape the package exists to make possible: one handle held across several
/// operations, rather than one reopen per call.
///
/// The `?` after each call is what the migration bought: the first operation
/// that does not complete leaves the case with the `Err` that names it, and the
/// `File` opened above is closed by its destructor on the way out.
fn handle_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("handle.txt")
    let writer: File = open(path, OpenMode.Write)?
    let opened = writer.is_open()
    let first: Int = writer.write("abc")?
    let second: Int = writer.write("de")?
    let closed: Int = writer.close()?
    let reader: File = open(path, OpenMode.Read)?
    let reopened = reader.is_open()
    let size: Int = reader.size()?
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 8)?
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let byte_a: U8 = unsafe { *first_slot }
    let fifth_slot: *const U8 = unsafe { first_slot + 4 }
    let byte_e: U8 = unsafe { *fifth_slot }
    let rewound: Int = reader.seek(0, SeekFrom.Start)?
    let after_rewind: Int = reader.read(block, 2)?
    let after_a: U8 = unsafe { *first_slot }
    let at_end: Int = reader.seek(0, SeekFrom.End)?
    let eof: Int = reader.read(block, 8)?
    let forward: Int = reader.seek(2, SeekFrom.Start)?
    let from_start: Int = reader.read(block, 1)?
    let at_byte: U8 = unsafe { *first_slot }
    let from_current: Int = reader.seek(1, SeekFrom.Current)?
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_bool(opened, true),
        check_int(first, 3),
        check_int(second, 2),
        check_int(closed, 0),
        check_bool(reopened, true),
        check_int(size, 5),
        check_int(taken, 5),
        check_int(byte_a as Int, 97),
        check_int(byte_e as Int, 101),
        check_int(rewound, 0),
        check_int(after_rewind, 2),
        check_int(after_a as Int, 97),
        check_int(at_end, 5),
        check_int(eof, 0),
        check_int(forward, 2),
        check_int(from_start, 1),
        check_int(at_byte as Int, 99),
        check_int(from_current, 4),
        check_int(closed_reader, 0),
        check_int(released, 0),
    ]))
}

/// `open` reports failure as an `Err` that names the operation, never as a value
/// with a property. The old shape — a `File` whose `is_open()` was false, on
/// which every other operation answered `-1` — is retired by rule 5, so the
/// case asserts the *reason* instead: `IoError.Open`, and an absent path that
/// `exists` still answers `false` about.
fn missing_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("absent.txt")
    let missing = open(path, OpenMode.Read)
    let missing_code = file_error_code(missing)
    let present = exists(path)
    let deeper_path = join_path(base_dir(), "no-dir/x.txt")
    let deeper = open(deeper_path, OpenMode.Write)
    let deeper_code = file_error_code(deeper)
    let empty_remove = remove_dir(base_dir())
    let released_deeper = free_string(deeper_path)
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(missing_code, 1),
        check_bool(present, false),
        check_int(deeper_code, 1),
        check_int(void_status(empty_remove), 0),
        check_int(released_deeper, 0),
        check_int(released, 0),
    ]))
}

/// `close` is the only early release, and it consumes its receiver, so there is
/// no second binding of the same open file to close again -- the double close
/// that the copyable view made observable is now a compile time error instead.
/// What remains observable is the consequence: an explicit `close` followed by the
/// scope exit is one `fclose` (the destructor finds the record released), a
/// later `open` of the same path sees exactly the bytes written, and the two
/// opens are independent records.
fn double_close_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("twice.txt")
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("xy")?
    let first: Int = writer.close()?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    // `close_file` is the free function shape of the same release and consumes
    // too, so the destructor afterwards releases nothing.
    let through_file: Int = close_file(reader)?
    let again: File = open(path, OpenMode.Read)?
    let second: Int = again.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_int(first, 0),
        check_int(size, 2),
        check_int(through_file, 0),
        check_int(second, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// The six file actions take `&self`, so one `let` binding serves every call
/// in a row without `var` and without being consumed: open for writing, write
/// twice, size it, seek, write again, `is_open`, then close. Before `&self`
/// this shape was impossible on one binding (`size` after `write` was "used
/// after move"), which is why the two type split existed at all.
fn borrowed_receiver_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("borrowed.txt")
    let file: File = open(path, OpenMode.Write)?
    let open_before = file.is_open()
    let first: Int = file.write("abc")?
    let second: Int = file.write("de")?
    let size: Int = file.size()?
    let rewound: Int = file.seek(0, SeekFrom.Start)?
    let third: Int = file.write("XY")?
    let still_open = file.is_open()
    let closed: Int = file.close()?
    let reader: File = open(path, OpenMode.Read)?
    let read_size: Int = reader.size()?
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 8)?
    let base_slot: *const U8 = unsafe { block as *const U8 }
    let byte_x: U8 = unsafe { *base_slot }
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_bool(open_before, true),
        check_int(first, 3),
        check_int(second, 2),
        check_int(size, 5),
        check_int(rewound, 0),
        check_int(third, 2),
        check_bool(still_open, true),
        check_int(closed, 0),
        check_int(read_size, 5),
        check_int(taken, 5),
        check_int(byte_x as Int, 88),
        check_int(closed_reader, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Append mode is `OpenMode.Append`: it opens at the end and the two writes are
/// both kept, which is what `append_file` used to be.
fn append_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("append.txt")
    let first: File = open(path, OpenMode.Write)?
    let seeded: Int = first.write("abc")?
    let first_closed: Int = first.close()?
    let second: File = open(path, OpenMode.Append)?
    let appended: Int = second.write("de")?
    let second_closed: Int = second.close()?
    let third: File = open(path, OpenMode.Append)?
    let appended_again: Int = third.write("fg")?
    let third_closed: Int = third.close()?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 8)?
    let base_slot: *const U8 = unsafe { block as *const U8 }
    let last_slot: *const U8 = unsafe { base_slot + 6 }
    let last: U8 = unsafe { *last_slot }
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(seeded, 3),
        check_int(first_closed, 0),
        check_int(appended, 2),
        check_int(second_closed, 0),
        check_int(appended_again, 2),
        check_int(third_closed, 0),
        check_int(size, 7),
        check_int(taken, 7),
        check_int(last as Int, 103),
        check_int(closed_reader, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// The path shaped one shots. `write_file` and `read_file` are thin wrappers
/// over the handle, and must keep working exactly as they did. `read_file` now
/// hands back a `String` whose length is the byte count — the tuple's second
/// slot was carrying the count, which the value already knows.
fn one_shot_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("one.txt")
    let renamed = file_path("renamed.txt")
    let written: Int = write_file(path, "hello, world")?
    let present = exists(path)
    let text: String = read_file(path)?
    let length = text.len()
    let first = expect_byte(text, 0)
    let last = expect_byte(text, 11)
    let middle = expect_byte(text, 7)
    let freed = free_string(text)
    rename_file(path, renamed)?
    let old_gone = exists(path)
    let new_size = join_path(base_dir(), "renamed.txt")
    let size_via_handle: File = open(new_size, OpenMode.Read)?
    let size: Int = size_via_handle.size()?
    let closed: Int = size_via_handle.close()?
    remove_file(renamed)?
    let missing_remove = remove_file(renamed)
    let missing_code = void_status(missing_remove)
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released_a = free_string(path)
    let released_b = free_string(renamed)
    let released_c = free_string(new_size)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 12),
        check_bool(present, true),
        check_int(length, 12),
        check_int(first, 104),
        check_int(last, 100),
        check_int(middle, 119),
        check_int(freed, 0),
        check_bool(old_gone, false),
        check_int(size, 12),
        check_int(closed, 0),
        check_int(missing_code, 0 - 6),
        check_int(void_status(empty_remove), 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
        check_int(released_c, 0),
    ]))
}

/// `read_file` on a path that cannot be read reports which step did not complete
/// and hands back no `String` at all, so there is nothing to release: the old
/// shape handed back an empty string the caller had to remember to free.
fn read_file_missing_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("nope.txt")
    let code = text_error_code(read_file(path))
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(code, 1),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Empty content is legal, and a read at end of file reports `0` rather than
/// an error: "no more bytes" is not a failure.
fn empty_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("empty.txt")
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("")?
    let closed: Int = writer.close()?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    var buffer: [U8; 4] = [9, 9, 9, 9]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 4)?
    let untouched_slot: *const U8 = unsafe { block as *const U8 }
    let untouched: U8 = unsafe { *untouched_slot }
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 0),
        check_int(closed, 0),
        check_int(size, 0),
        check_int(taken, 0),
        check_int(untouched as Int, 9),
        check_int(closed_reader, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// A short read leaves the bytes past the reported count alone: the caller sizes
/// the buffer and `fread` is not asked to clear it.
fn short_read_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("short.txt")
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("xy")?
    let closed: Int = writer.close()?
    let reader: File = open(path, OpenMode.Read)?
    var buffer: [U8; 6] = [1, 2, 3, 4, 5, 6]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 6)?
    let base_slot: *const U8 = unsafe { block as *const U8 }
    let first: U8 = unsafe { *base_slot }
    let second_slot: *const U8 = unsafe { base_slot + 1 }
    let second: U8 = unsafe { *second_slot }
    let third_slot: *const U8 = unsafe { base_slot + 2 }
    let third: U8 = unsafe { *third_slot }
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_int(closed, 0),
        check_int(taken, 2),
        check_int(first as Int, 120),
        check_int(second as Int, 121),
        check_int(third as Int, 3),
        check_int(closed_reader, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// A negative capacity is refused rather than passed to `fread`, which would read
/// it as a huge unsigned count. The refusal is `Err(IoError.Read)` now, so the
/// case can say which operation was refused instead of only that it was.
fn negative_capacity_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("negative.txt")
    let written: Int = write_file(path, "abc")?
    let reader: File = open(path, OpenMode.Read)?
    var buffer: [U8; 4] = [1, 2, 3, 4]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let refused = reader.read(block, 0 - 1)
    let refused_code = int_status(refused)
    let closed: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 3),
        check_int(refused_code, 0 - 2),
        check_int(closed, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Nested directories and a two segment child, which also exercises `join_path`
/// with a separator already present.
fn nested_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let inner = join_path(base_dir(), "inner")
    create_dir(inner)?
    let path = join_path(inner, "nested.txt")
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("nested")?
    let closed: Int = writer.close()?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    let closed_reader: Int = reader.close()?
    remove_file(path)?
    remove_dir(inner)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released_a = free_string(inner)
    let released_b = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 6),
        check_int(closed, 0),
        check_int(size, 6),
        check_int(closed_reader, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
    ]))
}

/// Defect: `fseek`/`ftell` were declared `-> Int` (64 bit) but C's `long`
/// is 32 bits on Win64, so every position past 2 GiB came back as
/// `4294967295` with no error and `size()` of a 3 GiB file reported 4 GiB-1.
/// They are `_fseeki64`/`_ftelli64` now, and the position round trip is the
/// cheap way to pin that without a 3 GiB file on disk: seeking well past the end
/// of a five byte file is legal, and the number read back is the number asked
/// for.
fn wide_position_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("wide.txt")
    let written: Int = write_file(path, "hello")?
    let reader: File = open(path, OpenMode.Read)?
    let moved: Int = reader.seek(5000000000, SeekFrom.Start)?
    let here: Int = reader.seek(0, SeekFrom.Current)?
    let beyond: Int = reader.seek(4294967396, SeekFrom.Start)?
    let beyond_here: Int = reader.seek(0, SeekFrom.Current)?
    let from_end: Int = reader.seek(0 - 2, SeekFrom.End)?
    let closed: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 5),
        check_int(moved, 5000000000),
        check_int(here, 5000000000),
        check_int(beyond, 4294967396),
        check_int(beyond_here, 4294967396),
        check_int(from_end, 3),
        check_int(closed, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Defect: every path entry point sent UTF-8 bytes to the narrow `fopen`/
/// `_access`/`_mkdir`/`_remove` family, which interprets them in the ANSI code
/// page, so a non-ASCII path existed everywhere except to this package —
/// `exists()` answered `false` for a file that was there. The entry points are
/// the `_w` ones now, with the UTF-8 to UTF-16 conversion `c_string` already
/// did becoming `w_string`.
fn utf8_path_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let folder = join_path(base_dir(), "中文目录")
    let stale_remove = remove_dir(folder)
    let stale_code = void_status(stale_remove)
    create_dir(folder)?
    let folder_exists = exists(folder)
    let path = join_path(folder, "中文.txt")
    let written: Int = write_file(path, "中文内容")?
    let path_exists = exists(path)
    let text: String = read_file(path)?
    let length = text.len()
    let freed_text = free_string(text)
    remove_file(path)?
    let gone = exists(path)
    remove_dir(folder)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released_folder = free_string(folder)
    let released_path = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(stale_code, 0 - 9),
        check_bool(folder_exists, true),
        check_int(written, 12),
        check_bool(path_exists, true),
        check_int(length, 12),
        check_int(freed_text, 0),
        check_bool(gone, false),
        check_int(void_status(empty_remove), 0),
        check_int(released_folder, 0),
        check_int(released_path, 0),
    ]))
}

/// The destructor is what closes a file. This case writes through an owner that is
/// never closed, leaves the scope that owns it, and reads the bytes back: the
/// only thing that could have flushed and closed the handle is `impl Drop`. A
/// missing destructor shows up as a zero byte (or a missing) file, not as a
/// wrong return code, which is why the assertion is on the content.
fn scope_close_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("scope.txt")
    let written: Int = write_in_scope(path)?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 8)?
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let byte_f: U8 = unsafe { *first_slot }
    let seventh_slot: *const U8 = unsafe { first_slot + 6 }
    let byte_d: U8 = unsafe { *seventh_slot }
    let closed: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 7),
        check_int(size, 7),
        check_int(taken, 7),
        check_int(byte_f as Int, 102),
        check_int(byte_d as Int, 100),
        check_int(closed, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Writes `flushed` through a `File` that is never closed. The `File` is owned
/// by this function's scope, so the destructor is the only thing that can close
/// it before `scope_close_status` reopens the path.
fn write_in_scope(path: String) -> Result[Int, IoError] {
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("flushed")?
    return Result.Ok(written)
}

/// Closing early and then leaving the scope must be one `fclose`, not two. An
/// explicit `close` sets the record closed, so the destructor finds nothing to
/// release; a second `fclose` of the same `FILE*` would be undefined
/// behaviour, and the observable proof that it did not happen is that the file
/// is still readable afterwards and holds exactly what was written.
fn early_close_status() -> Result[Int, IoError] {
    let status: Int = start_dir()?
    let path = file_path("early.txt")
    let written: Int = write_then_close(path)?
    let reader: File = open(path, OpenMode.Read)?
    let size: Int = reader.size()?
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken: Int = reader.read(block, 8)?
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let byte_e: U8 = unsafe { *first_slot }
    let fifth_slot: *const U8 = unsafe { first_slot + 4 }
    let byte_y: U8 = unsafe { *fifth_slot }
    let closed: Int = reader.close()?
    remove_file(path)?
    let empty_remove: Result[Void, IoError] = remove_dir(base_dir())
    let released = free_string(path)
    return Result.Ok(sum_statuses([
        check_int(status, 0),
        check_int(written, 5),
        check_int(size, 5),
        check_int(taken, 5),
        check_int(byte_e as Int, 101),
        check_int(byte_y as Int, 121),
        check_int(closed, 0),
        check_int(void_status(empty_remove), 0),
        check_int(released, 0),
    ]))
}

/// Writes `early`, closes explicitly, then leaves the scope with the `File` still
/// alive: the destructor runs on a record `close` already released.
fn write_then_close(path: String) -> Result[Int, IoError] {
    let writer: File = open(path, OpenMode.Write)?
    let written: Int = writer.write("early")?
    let closed: Int = writer.close()?
    if closed != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(written)
}

/// `free_string` is now gated on `std.memory.block_is_owned`: a `String` that
/// is not a live heap block is refused with a non-zero status and the memory is
/// not touched. Before the gate this case could not exist — `free_string("abc")`
/// reached `free` on a read only page and killed the process with
/// `0xC0000374` (STATUS_HEAP_CORRUPTION). The assertion reads the literal after
/// the refusal, so "refused" also means "still intact".
fn gate_status() -> Int {
    let literal: String = "abc"
    let refused: Int = free_string(literal)
    let first = expect_byte(literal, 0)
    let empty_literal: String = ""
    let empty_refused: Int = free_string(empty_literal)
    return check_int(refused, 1) + check_int(first, 97) + check_int(empty_refused, 1)
}

/// Case 19: the additive `AsyncFile` free-function surface. The same bytes are
/// written, sized and read back through the runtime ABI (`qlrt_io_*`) instead
/// of C stdio; the backend reports one of the two supported values (`1` = IOCP
/// reactor, `0` = the synchronous fallback), never anything else.
fn async_round_trip_status() -> Int {
    // `start_dir` can only remove an *empty* scratch directory, so whatever a
    // previous run (or the other async case) left here is cleared first.
    let stale_async: Result[Void, IoError] = remove_file(file_path("async.txt"))
    let stale_handle: Result[Void, IoError] = remove_file(file_path("async-handle.txt"))
    let started: Result[Int, IoError] = start_dir()
    let start_status: Int = match started {
        Result.Ok(unit) => 0,
        Result.Err(reason) => reason_code(reason),
    }
    if start_status != 0 {
        return start_status
    }
    let path: String = file_path("async.txt")
    let write_status: Int = check_int(int_status(async_write_file(path, "iocp")), 4)
    let read_status: Int = match async_read_file(path) {
        Result.Ok(contents) => {
            let bytes: Int = contents.len()
            free_string(contents)
            check_int(bytes, 4)
        }
        Result.Err(reason) => reason_code(reason),
    }
    let backend: Int = async_backend()
    let backend_status: Int = check_bool(backend >= 0 && backend <= 1, true)
    let leftover: Result[Void, IoError] = remove_file(path)
    return write_status + read_status + backend_status
}

/// Case 20: the owning-handle half of `AsyncFile`. `async_open` + methods +
/// `move self` `close` is a different code path from the free functions above,
/// and the "second close is a no-op" rule is shared with `File` through
/// `record_claim`, so its `Ok(0)` is pinned here too. The `Result` is threaded
/// with `?` rather than matched: `AsyncFile` has a destructor, so its payload
/// cannot be moved out of the enum by a `match` arm.
fn async_handle_score(path: String) -> Result[Int, IoError] {
    let file: AsyncFile = async_open(path, OpenMode.Write)?
    let wrote: Int = file.write("async handle")?
    if wrote != 12 {
        return Result.Err(IoError.Write)
    }
    let bytes: Int = file.size()?
    if bytes != 12 {
        return Result.Err(IoError.Seek)
    }
    let pending: Int = file.pending()
    if pending != 0 {
        return Result.Err(IoError.Write)
    }
    let moved: Int = file.seek(0, SeekFrom.Start)?
    if moved != 0 {
        return Result.Err(IoError.Seek)
    }
    file.cancel()?
    let closed: Int = file.close()?
    if closed != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}

fn async_handle_status() -> Int {
    let stale_async: Result[Void, IoError] = remove_file(file_path("async.txt"))
    let stale_handle: Result[Void, IoError] = remove_file(file_path("async-handle.txt"))
    let started: Result[Int, IoError] = start_dir()
    let start_status: Int = match started {
        Result.Ok(unit) => 0,
        Result.Err(reason) => reason_code(reason),
    }
    if start_status != 0 {
        return start_status
    }
    let path: String = file_path("async-handle.txt")
    let status: Int = int_status(async_handle_score(path))
    let leftover: Result[Void, IoError] = remove_file(path)
    return status
}

/// Case order: bit `n` of the exit code is case `n` below.
fn main() -> Int {
    // `start_dir` can only remove an empty scratch directory, so a previous
    // run that aborted mid-case would strand a file there and break every
    // later case. Clear the two files the async cases own before encoding.
    let stale_async: Result[Void, IoError] = remove_file(file_path("async.txt"))
    let stale_handle: Result[Void, IoError] = remove_file(file_path("async-handle.txt"))
    return encode_statuses([
        join_status(),
        int_status(handle_status()),
        int_status(missing_status()),
        int_status(double_close_status()),
        int_status(borrowed_receiver_status()),
        int_status(append_status()),
        int_status(one_shot_status()),
        int_status(read_file_missing_status()),
        int_status(empty_status()),
        int_status(short_read_status()),
        int_status(negative_capacity_status()),
        int_status(nested_status()),
        int_status(wide_position_status()),
        int_status(utf8_path_status()),
        int_status(scope_close_status()),
        int_status(early_close_status()),
        gate_status(),
        code_status(),
        async_round_trip_status(),
        async_handle_status(),
    ])
}

/// Every case above returns `0` on success, so the exit code names the first
/// failing case instead of only counting failures: case `n` failed iff
/// `exit & (1 << n)` is set. The previous form added the statuses, which
/// could not say *which* case broke once two of them disagreed, and it
/// overflowed a bit at a time as cases were appended.
fn encode_statuses[N](statuses: [Int; N]) -> Int {
    var encoded: Int = 0
    var bit: Int = 1
    for status in statuses {
        if status != 0 {
            encoded = encoded + bit
        }
        bit = bit * 2
    }
    return encoded
}
