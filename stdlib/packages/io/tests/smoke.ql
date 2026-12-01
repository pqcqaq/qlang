use std.io.File as File
use std.io.OpenMode as OpenMode
use std.io.SeekFrom as SeekFrom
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

// Every test writes under `target/ql/io-smoke`, which is inside the package's
// own `target/`, so the smoke run leaves nothing behind in the repository and
// needs no writable location beyond the build tree.
fn base_dir() -> String {
    return "target/ql/io-smoke"
}

/// Every case owns the same scratch directory and must be runnable in any order,
/// so each one clears what a previous case may have left and then creates it.
/// `remove_dir` reports `-1` for a directory that is not there, which is the
/// normal case for the first test to run; only the following `create_dir` is
/// an assertion.
fn start_dir() -> Int {
    let inner = join_path(base_dir(), "inner")
    let stale_inner = remove_dir(inner)
    let stale_base = remove_dir(base_dir())
    return create_dir(base_dir())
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

/// The byte at `index` of a `String`. The io package exposes no byte accessor,
/// and the string package is not a dependency of this one, so the smoke test
/// reads the record's pointer and adds the offset itself.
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
///
/// Defect fixed here: the child's leading separators used to be copied
/// verbatim (`"a"` + `"/b"` gave `"a//b"`) and an empty child used to get
/// a separator appended (`"a"` + `""` gave `"a/"`, a directory that need not
/// exist). Both sides are normalised now.
fn join_status() -> Int {
    let plain = join_path("a", "b")
    let trailing = join_path("a/", "b")
    let backslash = join_path("a\\\\", "b")
    let leading = join_path("", "b")
    let empty_child = join_path("a", "")
    let empty_parent_child = join_path("", "")
    let child_leading = join_path("a", "/b")
    let child_leading_run = join_path("a", "///b")
    let child_leading_with_trailing = join_path("a/", "/b")
    let deep = join_path("target/ql/io-smoke", "inner/file.txt")
    let plain_same = plain == "a/b"
    let trailing_same = trailing == "a/b"
    let backslash_same = backslash == "a\\\\b"
    let leading_same = leading == "b"
    let empty_child_same = empty_child == "a"
    let empty_parent_child_same = empty_parent_child == ""
    let child_leading_same = child_leading == "a/b"
    let child_leading_run_same = child_leading_run == "a/b"
    let child_leading_with_trailing_same = child_leading_with_trailing == "a/b"
    let deep_same = deep == "target/ql/io-smoke/inner/file.txt"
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
    ])
}

/// The handle API end to end: open for writing, write twice, close, reopen for
/// reading, size, read back, seek back to the start, read again, close. This is
/// the shape the package exists to make possible: one handle held across several
/// operations, rather than one reopen per call.
fn handle_status() -> Int {
    let status = start_dir()
    let path = file_path("handle.txt")
    let writer = open(path, OpenMode.Write)
    let opened = writer.is_open()
    let first = writer.write("abc")
    let second = writer.write("de")
    let closed = writer.close()
    let reader = open(path, OpenMode.Read)
    let reopened = reader.is_open()
    let size = reader.size()
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = reader.read(block, 8)
    let first_slot: *const U8 = unsafe { block as *const U8 }
    let byte_a: U8 = unsafe { *first_slot }
    let fifth_slot: *const U8 = unsafe { first_slot + 4 }
    let byte_e: U8 = unsafe { *fifth_slot }
    let rewound = reader.seek(0, SeekFrom.Start)
    let after_rewind = reader.read(block, 2)
    let after_a: U8 = unsafe { *first_slot }
    let at_end = reader.seek(0, SeekFrom.End)
    let eof = reader.read(block, 8)
    let forward = reader.seek(2, SeekFrom.Start)
    let from_start = reader.read(block, 1)
    let at_byte: U8 = unsafe { *first_slot }
    let from_current = reader.seek(1, SeekFrom.Current)
    let closed_reader = reader.close()
    let removed = remove_file(path)
    let released = free_string(path)
    return sum_statuses([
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
        check_int(removed, 0),
        check_int(released, 0),
    ])
}

/// `open` reports failure as a property of the value, not as a second return
/// slot: a missing path yields a `File` whose `is_open()` is false and whose
/// every other operation reports `-1`.
fn missing_status() -> Int {
    let status = start_dir()
    let path = file_path("absent.txt")
    let missing = open(path, OpenMode.Read)
    let opened = missing.is_open()
    var buffer: [U8; 4] = [7, 7, 7, 7]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = missing.read(block, 4)
    let size = missing.size()
    let sought = missing.seek(0, SeekFrom.Start)
    let wrote = missing.write("abc")
    let closed = missing.close()
    let untouched_slot: *const U8 = unsafe { block as *const U8 }
    let untouched: U8 = unsafe { *untouched_slot }
    let present = exists(path)
    let deeper = open(join_path(base_dir(), "no-dir/x.txt"), OpenMode.Write)
    let deeper_open = deeper.is_open()
    let deeper_closed = deeper.close()
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_bool(opened, false),
        check_int(taken, 0 - 1),
        check_int(size, 0 - 1),
        check_int(sought, 0 - 1),
        check_int(wrote, 0 - 1),
        check_int(closed, 0),
        check_int(untouched as Int, 7),
        check_bool(present, false),
        check_bool(deeper_open, false),
        check_int(deeper_closed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// `close` is idempotent. On one binding that is a compile time certainty
/// (`move self` makes the second call `used after move`), so the case that can
/// still go wrong at run time is a *copy*: `File` is a copyable aggregate, and
/// the two copies share one record, so the second close must find it closed and
/// touch nothing rather than `fclose` the same handle twice.
fn double_close_status() -> Int {
    let status = start_dir()
    let path = file_path("twice.txt")
    let writer = open(path, OpenMode.Write)
    let written = writer.write("xy")
    let alias = writer
    let first = writer.close()
    let second = alias.close()
    let reader = open(path, OpenMode.Read)
    let size = reader.size()
    let reader_alias = reader
    let through_file = close_file(reader)
    let through_alias = close_file(reader_alias)
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_int(first, 0),
        check_int(second, 0),
        check_int(size, 2),
        check_int(through_file, 0),
        check_int(through_alias, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// What a closed `File` answers. `close` consumes the binding it is called on,
/// so the observable case is a copy taken before the close: the record is shared,
/// so the copy must report the handle as gone and every operation as `-1` rather
/// than reach a released `FILE*`.
fn closed_state_status() -> Int {
    let status = start_dir()
    let path = file_path("closed.txt")
    let writer = open(path, OpenMode.Write)
    let written = writer.write("xy")
    let watcher = writer
    let open_before = watcher.is_open()
    let closed = writer.close()
    let open_after = watcher.is_open()
    var buffer: [U8; 4] = [7, 7, 7, 7]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = watcher.read(block, 4)
    let size = watcher.size()
    let sought = watcher.seek(0, SeekFrom.Start)
    let wrote = watcher.write("z")
    let untouched_slot: *const U8 = unsafe { block as *const U8 }
    let untouched: U8 = unsafe { *untouched_slot }
    let closed_again = watcher.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_bool(open_before, true),
        check_int(closed, 0),
        check_bool(open_after, false),
        check_int(taken, 0 - 1),
        check_int(size, 0 - 1),
        check_int(sought, 0 - 1),
        check_int(wrote, 0 - 1),
        check_int(untouched as Int, 7),
        check_int(closed_again, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}
/// Append mode is `OpenMode.Append`: it opens at the end and the two writes are
/// both kept, which is what `append_file` used to be.
fn append_status() -> Int {
    let status = start_dir()
    let path = file_path("append.txt")
    let first = open(path, OpenMode.Write)
    let seeded = first.write("abc")
    let first_closed = first.close()
    let second = open(path, OpenMode.Append)
    let appended = second.write("de")
    let second_closed = second.close()
    let third = open(path, OpenMode.Append)
    let appended_again = third.write("fg")
    let third_closed = third.close()
    let reader = open(path, OpenMode.Read)
    let size = reader.size()
    var buffer: [U8; 8] = [0, 0, 0, 0, 0, 0, 0, 0]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = reader.read(block, 8)
    let base_slot: *const U8 = unsafe { block as *const U8 }
    let last_slot: *const U8 = unsafe { base_slot + 6 }
    let last: U8 = unsafe { *last_slot }
    let closed_reader = reader.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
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
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// The path shaped one shots. `write_file` and `read_file` are thin wrappers
/// over the handle, and must keep working exactly as they did.
fn one_shot_status() -> Int {
    let status = start_dir()
    let path = file_path("one.txt")
    let renamed = file_path("renamed.txt")
    let written = write_file(path, "hello, world")
    let present = exists(path)
    let read = read_file(path)
    let (text, length) = read
    let first = byte_at(text, 0)
    let last = byte_at(text, 11)
    let middle = byte_at(text, 7)
    let freed = free_string(text)
    let rename_status = rename_file(path, renamed)
    let old_gone = exists(path)
    let new_size = join_path(base_dir(), "renamed.txt")
    let size_via_handle = open(new_size, OpenMode.Read)
    let size = size_via_handle.size()
    let closed = size_via_handle.close()
    let removed = remove_file(renamed)
    let missing_remove = remove_file(renamed)
    let empty_remove = remove_dir(base_dir())
    let released_a = free_string(path)
    let released_b = free_string(renamed)
    let released_c = free_string(new_size)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 12),
        check_bool(present, true),
        check_int(length, 12),
        check_int(first, 104),
        check_int(last, 100),
        check_int(middle, 119),
        check_int(freed, 0),
        check_int(rename_status, 0),
        check_bool(old_gone, false),
        check_int(size, 12),
        check_int(closed, 0),
        check_int(removed, 0),
        check_int(missing_remove, 0 - 1),
        check_int(empty_remove, 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
        check_int(released_c, 0),
    ])
}

/// `read_file` on a path that cannot be read still hands back an empty string
/// for the caller to release, and reports `-1` as the byte count.
fn read_file_missing_status() -> Int {
    let status = start_dir()
    let path = file_path("nope.txt")
    let read = read_file(path)
    let (text, count) = read
    let freed = free_string(text)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(count, 0 - 1),
        check_int(freed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// Empty content is legal, and a read at end of file reports `0` rather than
/// `-1`: "no more bytes" is not a failure.
fn empty_status() -> Int {
    let status = start_dir()
    let path = file_path("empty.txt")
    let writer = open(path, OpenMode.Write)
    let written = writer.write("")
    let closed = writer.close()
    let reader = open(path, OpenMode.Read)
    let size = reader.size()
    var buffer: [U8; 4] = [9, 9, 9, 9]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = reader.read(block, 4)
    let untouched_slot: *const U8 = unsafe { block as *const U8 }
    let untouched: U8 = unsafe { *untouched_slot }
    let closed_reader = reader.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 0),
        check_int(closed, 0),
        check_int(size, 0),
        check_int(taken, 0),
        check_int(untouched as Int, 9),
        check_int(closed_reader, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// A short read leaves the bytes past the reported count alone: the caller sizes
/// the buffer and `fread` is not asked to clear it.
fn short_read_status() -> Int {
    let status = start_dir()
    let path = file_path("short.txt")
    let writer = open(path, OpenMode.Write)
    let written = writer.write("xy")
    let closed = writer.close()
    let reader = open(path, OpenMode.Read)
    var buffer: [U8; 6] = [1, 2, 3, 4, 5, 6]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = reader.read(block, 6)
    let base_slot: *const U8 = unsafe { block as *const U8 }
    let first: U8 = unsafe { *base_slot }
    let second_slot: *const U8 = unsafe { base_slot + 1 }
    let second: U8 = unsafe { *second_slot }
    let third_slot: *const U8 = unsafe { base_slot + 2 }
    let third: U8 = unsafe { *third_slot }
    let closed_reader = reader.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 2),
        check_int(closed, 0),
        check_int(taken, 2),
        check_int(first as Int, 120),
        check_int(second as Int, 121),
        check_int(third as Int, 3),
        check_int(closed_reader, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// A negative capacity is refused rather than passed to `fread`, which would read
/// it as a huge unsigned count.
fn negative_capacity_status() -> Int {
    let status = start_dir()
    let path = file_path("negative.txt")
    let written = write_file(path, "abc")
    let reader = open(path, OpenMode.Read)
    var buffer: [U8; 4] = [1, 2, 3, 4]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let refused = reader.read(block, 0 - 1)
    let closed = reader.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 3),
        check_int(refused, 0 - 1),
        check_int(closed, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// Nested directories and a two segment child, which also exercises `join_path`
/// with a separator already present.
fn nested_status() -> Int {
    let status = start_dir()
    let inner = join_path(base_dir(), "inner")
    let nested = create_dir(inner)
    let path = join_path(inner, "nested.txt")
    let writer = open(path, OpenMode.Write)
    let written = writer.write("nested")
    let closed = writer.close()
    let reader = open(path, OpenMode.Read)
    let size = reader.size()
    let closed_reader = reader.close()
    let removed = remove_file(path)
    let removed_inner = remove_dir(inner)
    let empty_remove = remove_dir(base_dir())
    let released_a = free_string(inner)
    let released_b = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(nested, 0),
        check_int(written, 6),
        check_int(closed, 0),
        check_int(size, 6),
        check_int(closed_reader, 0),
        check_int(removed, 0),
        check_int(removed_inner, 0),
        check_int(empty_remove, 0),
        check_int(released_a, 0),
        check_int(released_b, 0),
    ])
}

/// Defect: `fseek`/`ftell` were declared `-> Int` (64 bit) but C's `long`
/// is 32 bits on Win64, so every position past 2 GiB came back as
/// `4294967295` with no error and `size()` of a 3 GiB file reported 4 GiB-1.
/// They are `_fseeki64`/`_ftelli64` now, and the position round trip is the
/// cheap way to pin that without a 3 GiB file on disk: seeking well past the end
/// of a five byte file is legal, and the number read back is the number asked
/// for.
fn wide_position_status() -> Int {
    let status = start_dir()
    let path = file_path("wide.txt")
    let written = write_file(path, "hello")
    let reader = open(path, OpenMode.Read)
    let moved = reader.seek(5000000000, SeekFrom.Start)
    let here = reader.seek(0, SeekFrom.Current)
    let beyond = reader.seek(4294967396, SeekFrom.Start)
    let beyond_here = reader.seek(0, SeekFrom.Current)
    let from_end = reader.seek(0 - 2, SeekFrom.End)
    let closed = reader.close()
    let removed = remove_file(path)
    let empty_remove = remove_dir(base_dir())
    let released = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(written, 5),
        check_int(moved, 5000000000),
        check_int(here, 5000000000),
        check_int(beyond, 4294967396),
        check_int(beyond_here, 4294967396),
        check_int(from_end, 3),
        check_int(closed, 0),
        check_int(removed, 0),
        check_int(empty_remove, 0),
        check_int(released, 0),
    ])
}

/// Defect: every path entry point sent UTF-8 bytes to the narrow `fopen`/
/// `_access`/`_mkdir`/`_remove` family, which interprets them in the ANSI code
/// page, so a non-ASCII path existed everywhere except to this package —
/// `exists()` answered `false` for a file that was there. The entry points are
/// the `_w` ones now, with the UTF-8 to UTF-16 conversion `c_string` already
/// did becoming `w_string`.
fn utf8_path_status() -> Int {
    let status = start_dir()
    let folder = join_path(base_dir(), "中文目录")
    let stale_remove = remove_dir(folder)
    let made = create_dir(folder)
    let folder_exists = exists(folder)
    let path = join_path(folder, "中文.txt")
    let written = write_file(path, "中文内容")
    let path_exists = exists(path)
    let read = read_file(path)
    let (text, length) = read
    let freed_text = free_string(text)
    let removed = remove_file(path)
    let gone = exists(path)
    let dropped = remove_dir(folder)
    let empty_remove = remove_dir(base_dir())
    let released_folder = free_string(folder)
    let released_path = free_string(path)
    return sum_statuses([
        check_int(status, 0),
        check_int(stale_remove, 0 - 1),
        check_int(made, 0),
        check_bool(folder_exists, true),
        check_int(written, 12),
        check_bool(path_exists, true),
        check_int(length, 12),
        check_int(freed_text, 0),
        check_int(removed, 0),
        check_bool(gone, false),
        check_int(dropped, 0),
        check_int(empty_remove, 0),
        check_int(released_folder, 0),
        check_int(released_path, 0),
    ])
}

fn main() -> Int {
    return join_status() + handle_status() + missing_status() + double_close_status() + closed_state_status() + append_status() + one_shot_status() + read_file_missing_status() + empty_status() + short_read_status() + negative_capacity_status() + nested_status() + wide_position_status() + utf8_path_status()
}