use std.io.append_file as append_file
use std.io.create_dir as create_dir
use std.io.create_file as create_file
use std.io.exists as exists
use std.io.file_size as file_size
use std.io.free_string as free_string
use std.io.join_path as join_path
use std.io.read_all as read_all
use std.io.read_file as read_file
use std.io.remove_dir as remove_dir
use std.io.remove_file as remove_file
use std.io.rename_file as rename_file
use std.io.write_file as write_file

// Every test writes under `target/ql/io-smoke`, which is inside the package's
// own `target/`, so the smoke run leaves nothing behind in the repository and
// needs no writable location beyond the build tree.
fn base_dir() -> String {
    return "target/ql/io-smoke"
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

/// The byte at `index` of a `String`. `std.io` exposes no byte accessor, and
/// the string package is not a dependency of this one, so the smoke test reads
/// the record's pointer and adds the offset itself.
fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn byte_at(text: String, index: Int) -> Int {
    let base = text_base(text)
    let slot: *const U8 = unsafe { base + index }
    let value: U8 = unsafe { *slot }
    return value as Int
}

/// `join_path` is the only `String` concatenation the package offers, so its
/// separator handling is checked directly rather than through a file.
fn join_status() -> Int {
    let plain = join_path("a", "b")
    let trailing = join_path("a/", "b")
    let backslash = join_path("a\\", "b")
    let leading = join_path("", "b")
    let empty_child = join_path("a", "")
    let deep = join_path("target/ql/io-smoke", "inner/file.txt")
    let plain_same = plain == "a/b"
    let trailing_same = trailing == "a/b"
    let backslash_same = backslash == "a\\b"
    let leading_same = leading == "b"
    let empty_child_same = empty_child == "a/"
    let deep_same = deep == "target/ql/io-smoke/inner/file.txt"
    let released_a = free_string(plain)
    let released_b = free_string(trailing)
    let released_c = free_string(leading)
    let released_d = free_string(deep)
    let released_e = free_string(backslash)
    let released_f = free_string(empty_child)
    return sum_statuses([
        check_bool(plain_same, true),
        check_bool(trailing_same, true),
        check_bool(backslash_same, true),
        check_bool(leading_same, true),
        check_bool(empty_child_same, true),
        check_bool(deep_same, true),
        check_int(released_a, 0),
        check_int(released_b, 0),
        check_int(released_c, 0),
        check_int(released_d, 0),
        check_int(released_e, 0),
        check_int(released_f, 0),
    ])
}

/// Writes `name` and reads it back through a caller buffer, checking the byte
/// count and the first and last bytes. The buffer is a fixed array on the stack,
/// which is the shape `read_file` is meant for.
fn round_trip(name: String, contents: String) -> Int {
    let path = file_path(name)
    let written = write_file(path, contents)
    let size = file_size(path)
    let present = exists(path)
    let length = size
    let expected_first = byte_at(contents, 0)
    let expected_last = byte_at(contents, length - 1)
    var buffer: [U8; 32] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let read_count = read_file(path, block, 32)
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let first: U8 = unsafe { *first_slot }
    let last_slot: *const U8 = unsafe { first_slot + (length - 1) }
    let last: U8 = unsafe { *last_slot }
    let removed = remove_file(path)
    let gone = exists(path)
    let released = free_string(path)
    return sum_statuses([
        check_int(written, length),
        check_int(size, length),
        check_bool(present, true),
        check_int(read_count, length),
        check_int(first as Int, expected_first),
        check_int(last as Int, expected_last),
        check_int(removed, 0),
        check_bool(gone, false),
        check_int(released, 0),
    ])
}

/// The public API against a file it creates, appends to, renames, and deletes.
fn path_status() -> Int {
    let status = create_dir(base_dir())
    let path = file_path("path.txt")
    let renamed = file_path("renamed.txt")
    let first = write_file(path, "abc")
    let second = append_file(path, "de")
    let third = append_file(path, "fg")
    let grown = file_size(path)
    let rename_status = rename_file(path, renamed)
    let old_gone = exists(path)
    let new_present = exists(renamed)
    let new_size = file_size(renamed)
    let removed = remove_file(renamed)
    let missing_remove = remove_file(renamed)
    let missing_size = file_size(renamed)
    let empty_remove = remove_dir(base_dir())
    let released_a = free_string(path)
    let released_b = free_string(renamed)
    return sum_statuses([
        check_int(status, 0),
        check_int(first, 3),
        check_int(second, 2),
        check_int(third, 2),
        check_int(grown, 7),
        check_int(rename_status, 0),
        check_bool(old_gone, false),
        check_bool(new_present, true),
        check_int(new_size, 7),
        check_int(removed, 0),
        check_int(missing_remove, 0 - 1),
        check_int(missing_size, 0 - 1),
        check_int(empty_remove, 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
    ])
}

/// `read_all` allocates a `String` and the caller frees it. The returned
/// length is the byte count, so content that is not valid text still survives.
fn read_all_status() -> Int {
    let status = create_dir(base_dir())
    let path = file_path("all.txt")
    let written = write_file(path, "hello, world")
    let (text, length) = read_all(path)
    let size = file_size(path)
    let first = byte_at(text, 0)
    let last = byte_at(text, 11)
    let middle = byte_at(text, 7)
    let freed = free_string(text)
    let removed = remove_file(path)
    let missing = file_path("all.txt")
    let absent = read_all(missing)
    let (absent_text, absent_status) = absent
    let absent_freed = free_string(absent_text)
    let empty_remove = remove_dir(base_dir())
    let released_a = free_string(path)
    let released_b = free_string(missing)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 12),
        check_int(length, 12),
        check_int(size, 12),
        check_int(first, 104),
        check_int(last, 100),
        check_int(middle, 119),
        check_int(freed, 0),
        check_int(removed, 0),
        check_int(absent_status, 0 - 1),
        check_int(absent_freed, 0),
        check_int(empty_remove, 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
    ])
}

/// Failure paths: every entry point reports `-1` rather than trapping when the
/// path cannot be used. Writing into a missing directory is the write failure,
/// and creating a directory whose parent is missing is the directory failure.
fn failure_status() -> Int {
    let missing_dir = join_path(base_dir(), "absent-dir")
    let path = join_path(missing_dir, "x.txt")
    let other = join_path(missing_dir, "y.txt")
    let missing_write = write_file(path, "abc")
    let missing_append = append_file(path, "abc")
    let missing_create = create_file(path)
    let missing_read = read_all(path)
    let (missing_text, missing_status) = missing_read
    let missing_freed = free_string(missing_text)
    let missing_exists = exists(path)
    let missing_rename = rename_file(path, other)
    var buffer: [U8; 4] = [0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let missing_read_file = read_file(path, block, 4)
    let missing_dir_build = create_dir(join_path(base_dir(), "deep/deeper"))
    let released_a = free_string(missing_dir)
    let released_b = free_string(path)
    let released_c = free_string(other)
    return sum_statuses([
        check_int(missing_write, 0 - 1),
        check_int(missing_append, 0 - 1),
        check_int(missing_create, 0 - 1),
        check_int(missing_status, 0 - 1),
        check_int(missing_freed, 0),
        check_bool(missing_exists, false),
        check_int(missing_rename, 0 - 1),
        check_int(missing_read_file, 0 - 1),
        check_int(missing_dir_build, 0 - 1),
        check_int(released_a, 0),
        check_int(released_b, 0),
        check_int(released_c, 0),
    ])
}

/// Empty content is legal: `write_file` reports zero bytes and `read_file`
/// reports a zero-byte read, not a failure.
fn empty_status() -> Int {
    let status = create_dir(base_dir())
    let path = file_path("empty.txt")
    let written = write_file(path, "")
    let size = file_size(path)
    var buffer: [U8; 4] = [9, 9, 9, 9]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let read_count = read_file(path, block, 4)
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let first: U8 = unsafe { *first_slot }
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 0),
        check_int(size, 0),
        check_int(read_count, 0),
        check_int(first as Int, 9),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// A read that only fills part of the buffer must leave the bytes past the
/// return value alone, because the caller sizes the buffer and `fread` is not
/// asked to clear it.
fn short_read_status() -> Int {
    let status = create_dir(base_dir())
    let path = file_path("short.txt")
    let written = write_file(path, "xy")
    var buffer: [U8; 6] = [1, 2, 3, 4, 5, 6]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let read_count = read_file(path, block, 6)
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let first: U8 = unsafe { *first_slot }
    let second_slot: *const U8 = unsafe { first_slot + 1 }
    let second: U8 = unsafe { *second_slot }
    let third_slot: *const U8 = unsafe { first_slot + 2 }
    let third: U8 = unsafe { *third_slot }
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_int(read_count, 2),
        check_int(first as Int, 120),
        check_int(second as Int, 121),
        check_int(third as Int, 3),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// `round_trip` itself, over content of a few sizes inside a nested directory,
/// which also exercises `join_path` with a two-segment child.
fn nested_status() -> Int {
    let status = create_dir(base_dir())
    let inner = join_path(base_dir(), "inner")
    let nested = create_dir(inner)
    let short = round_trip("inner/short.txt", "abc")
    let exact = round_trip("inner/exact.txt", "0123456789abcdefghijklmnopqrstuv")
    let removed = remove_dir(inner)
    let empty_remove = remove_dir(base_dir())
    let released_a = free_string(inner)
    return sum_statuses([
        check_int(status, 0),
        check_int(nested, 0),
        check_int(short, 0),
        check_int(exact, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released_a, 0),
    ])
}

fn main() -> Int {
    return join_status() + path_status() + read_all_status() + failure_status() + empty_status() + short_read_status() + nested_status()
}
