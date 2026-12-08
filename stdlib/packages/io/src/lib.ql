package std.io

// File input and output over the C standard library, written entirely in Qlang.
//
// The surface is UNIX shaped: `open` hands back a `File` that stays open, and
// `read` / `write` / `seek` / `size` act on it. The path shaped one shots
// (`write_file`, `read_file`) are thin wrappers over the handle, the way `cat`
// is a thin wrapper over `read(2)`; they exist because opening, sizing and
// closing a whole file is one obvious operation, not because every call should
// reopen a path.
//
// Lifecycle:
// - `open` is the only constructor and reports failure as a value:
//   `Result[File, IoError]`. A failed open is an `Err`, never a half built
//   `File` the caller has to interrogate. (`Option` and `Result` both cross a
//   package boundary now, given the consuming package lists `std.result` in its
//   own `qlang.toml`; the old "which does not cross a package boundary yet"
//   clause was measured false and is gone.)
// - **The destructor closes.** `File` implements `Drop`, so leaving the scope
//   that owns a `File` runs `fclose` on whatever handle is still open. Nothing
//   in the caller has to remember a `close`: that is the point of the type.
// - **`close` is early release**, not the normal path. It releases the handle
//   now and lets the destructor see an already closed record, so a `close`
//   followed by leaving the scope is one `fclose`, not two. Call it when the
//   caller wants the error status of the close itself, or wants the handle gone
//   before the end of the scope.
// - **One type.** `File` is the owner *and* the call surface. `open` hands
//   back one value and the file actions are methods on it; there is no second,
//   copyable "view" type and no `.handle` hop. This is the UNIX shape the
//   surface is named after: one value per `open`, and every later operation
//   acts on that value.
// - A method that only reads the record takes `&self`, so repeated calls do not
//   consume the owner: `let file: File = open(..)?` then `file.size()`,
//   `file.read(..)`, `file.write(..)` all borrow. `&self` (2026-12-05) passes
//   the receiver by place and reads through it, so the owner binding stays
//   usable and the call site needs no `var`. `read` still writes through the
//   caller's `buffer`: that is what `self` *points at*, not `self`, and `&self`
//   forbids writing the record, not the memory it names.
// - **`close` is the one early release and it consumes** (`move self`): the
//   calling binding is gone afterwards and the destructor then sees an already
//   closed record. The normal path never calls it -- the destructor does.
// - The record holds `{ handle, open }` and `record_claim` reads the flag and
//   clears it in one place, so "the second close touches nothing" is decided
//   there. Whichever of the destructor and `close` runs first wins; the other
//   sees `open == 0` and does nothing.
// - The record is deliberately never freed. Sixteen bytes per `open` stay alive
//   so that a close path can never read a released record; that is visible
//   rather than unsound.
//
// Async files (S4.3):
// - `AsyncFile` is the additive, runtime backed sibling of `File`: same
//   `{handle, open}` record shape and the same `Result` surface, but
//   `read`/`write`/`seek`/`size`/`flush` go through `qlrt_io_*`. On Windows the
//   owner thread parks on an IOCP completion port, so one fiber waiting on a
//   pipe or a slow device does not stall the others; other platforms run the
//   same calls synchronously (identical values, no concurrency win).
// - `File` is untouched: the C stdio surface above stays the portable default.
//
// Fiber aware `File` I/O (S4.5):
// - A single `File.read` / `File.write` of at least `POOL_MIN_BYTES` bytes is
//   handed to the runtime's controlled blocking pool (`std.task.spawn_blocking`)
//   instead of running on the calling fiber; the owning fiber yields until the
//   pool worker finishes (`std.task.join_blocking`), so other fibers -- a
//   ticker, a second reader -- keep running while the C `fread`/`fwrite` is
//   blocked in the CRT. The buffer and the `FILE*` are borrowed for the
//   duration of that one call, exactly as with the synchronous path.
// - Smaller requests stay synchronous: a pool round trip costs tens of
//   microseconds, more than a small `fread` itself, so the threshold keeps the
//   common path at C speed (see `target/s45spike2/plan.md` P5 numbers).
// - The fallback is the old path, not an error: if the blocking pool cannot be
//   used (`spawn_blocking` returns 0) or the join fails, the call runs the
//   same `fread`/`fwrite` synchronously and returns the same value it always
//   did. Nothing about the surface, the record, or the error table changed.
// - `close`, the destructor, and `Drop` never touch the pool: suspending a
//   fiber inside a destructor is not a supported shape, and `fclose` only
//   flushes one CRT buffer. `File` exposes no `flush` method, so there is no
//   flush path to move to the pool: the only flush on this surface is the
//   `fclose` inside `close`/`Drop`/`write_file`, and it stays synchronous.
// - Frontier (same `File` borrowed by more than one fiber): the CRT locks one
//   `fread`/`fwrite` against another on a `FILE*`, so concurrent calls are not
//   UB, but they interleave the shared file position and the shared buffer
//   contract. The supported shape is one in-flight `read`/`write`/`seek` per
//   `File`; a caller that wants a second concurrent reader should `open` a
//   second `File`. Only the size split is fiber aware: a request below
//   `POOL_MIN_BYTES` still runs synchronously on the calling fiber, so it is a
//   short file position step, not a suspension point.
//
// Conventions:
// - Anything that can fail reports `Err(<operation>)` through `Result`, where
//   the payload names the operation that did not complete (`IoError.Read`,
//   `IoError.Open`, ...). A byte count is a count on success, `0` at end of
//   file; a position is an absolute byte offset. Neither is a failure report
//   any more: `-1` was the old spelling and is gone from this public face.
// - `exists` is the one query that answers yes/no rather than failing: "is
//   there an entry here" has no reason to name.
// - `read` fills a caller supplied buffer and never allocates; `write` takes a
//   `String` (the only value in the language that is already bytes plus a
//   length) and never allocates.
// - Paths are UTF-8 `String`s, converted to a NUL terminated UTF-16 block and
//   handed to the wide entry points (`_wfopen`, `_wremove`, `_wrename`,
//   `_wmkdir`, `_wrmdir`, `_waccess`). That is not a detail: the narrow
//   entry points read their argument in the process ANSI code page, so a path
//   with a character outside it silently failed to open while `exists` said
//   false about a file that was there. The conversion is
//   `MultiByteToWideChar(CP_UTF8)` so the bytes in the `String` are what
//   the call means, whatever the locale.
// - Sizes and positions are 64 bit: `_fseeki64` / `_ftelli64`. C's `long`
//   is 32 bits on this target, so the narrow pair reported every file of
//   2 GiB or more as `4294967295` and `read_file` could not size its buffer.
// - `String` has no destructor, so a function that allocates one hands
//   ownership to its caller: `read_file` and `join_path` are released with
//   `free_string`.

use std.memory.block_is_owned as block_is_owned
use std.option.unwrap_or as unwrap_or
use std.result.Result as Result
use std.string.String.{concat, len, byte_at, slice, cell}
use std.task.join_blocking as join_blocking
use std.task.spawn_blocking as spawn_blocking

/// S4.5 threshold: a `File.read` / `File.write` request of at least this many
/// bytes is handed to the runtime blocking pool so the owning fiber yields;
/// anything smaller runs synchronously. 64 KiB is where a C `fread`/`fwrite`
/// costs clearly more than one pool round trip (~20-45 us on the measured
/// machine), so moving it off the fiber is a win; below it, the round trip is
/// the larger cost and the synchronous path is kept (see
/// `target/s45spike2/plan.md` P5 numbers).
const POOL_MIN_BYTES: Int = 65536

/// Pooled-path result: the blocking pool refused the job, so the caller runs
/// the same `fread`/`fwrite` on the calling fiber (the old behavior).
const POOL_UNAVAILABLE: Int = 0 - 1

/// Pooled-path result: the job was accepted but waiting for it failed; the
/// caller reports the operation error instead of falling back.
const POOL_FAILED: Int = 0 - 2

/// Why an `std.io` operation did not complete. One variant per operation, named
/// after the operation rather than after an `errno`, because the only decision a
/// caller makes is which step failed. The enum is not `Error` (`std.result` and
/// `std.option` would collide with any other package exporting the same name)
/// and carries no platform specific detail: `errno` values differ between MSVC
/// and POSIX, and putting them on the public face would put that difference in
/// every signature.
pub enum IoError {
    Open,
    Read,
    Write,
    Seek,
    Close,
    Remove,
    Rename,
    CreateDir,
    RemoveDir,
    Alloc,
    /// S4.3：在途的异步操作被 `AsyncFile.cancel` 取消（返回码 `-2`）。
    Cancelled,
}

impl IoError {
    /// 退出码/日志必须落成整数，而枚举分支才是调用方该用的判断方式：
    /// 这里给出每个变体一个稳定的正整数（0 是成功），数值一经发布只增不改，
    /// 并且刻意不与 `reason_code` 之外的任何编号共享，避免两套码表漂移。
    pub fn code(&self) -> Int {
        return match self {
            IoError.Open => 1,
            IoError.Read => 2,
            IoError.Write => 3,
            IoError.Seek => 4,
            IoError.Close => 5,
            IoError.Remove => 6,
            IoError.Rename => 7,
            IoError.CreateDir => 8,
            IoError.RemoveDir => 9,
            IoError.Alloc => 10,
            IoError.Cancelled => 11,
        }
    }
}

extern "c" {
    fn _wfopen(path: *const U16, mode: *const U16) -> *mut U8
    fn fwrite(bytes: *const U8, size: Int, count: Int, handle: *mut U8) -> Int
    fn fread(bytes: *mut U8, size: Int, count: Int, handle: *mut U8) -> Int
    fn fclose(handle: *mut U8) -> Int
    fn _fseeki64(handle: *mut U8, offset: Int, origin: Int) -> Int
    fn _ftelli64(handle: *mut U8) -> Int
    fn _wremove(path: *const U16) -> Int
    fn _wrename(old_path: *const U16, new_path: *const U16) -> Int
    fn _wmkdir(path: *const U16) -> Int
    fn _wrmdir(path: *const U16) -> Int
    fn _waccess(path: *const U16, mode: Int) -> Int
    fn MultiByteToWideChar(codepage: Int, flags: Int, source: *const U8, count: Int, target: *mut U16, capacity: Int) -> Int
    fn malloc(size: Int) -> *mut U8
    fn free(block: *mut U8)
    // S4.3：异步文件 ABI（qlrt_io_*）。Windows 下由 IOCP reactor 实现；其它
    // 平台是可移植的同步实现，签名与返回值语义完全相同（见 io.rs 的后端契约）。
    fn qlrt_io_open(path: *const U16, mode: Int) -> *mut U8
    fn qlrt_io_read(file: *mut U8, buffer: *mut U8, capacity: Int) -> Int
    fn qlrt_io_write(file: *mut U8, buffer: *const U8, length: Int) -> Int
    fn qlrt_io_seek(file: *mut U8, offset: Int, whence: Int) -> Int
    fn qlrt_io_size(file: *mut U8) -> Int
    fn qlrt_io_flush(file: *mut U8) -> Int
    fn qlrt_io_pending(file: *mut U8) -> Int
    fn qlrt_io_cancel(file: *mut U8) -> Int
    fn qlrt_io_close(file: *mut U8) -> Int
    fn qlrt_io_backend() -> Int
}

/// How a file is opened. An enum rather than the `"rb"` / `"wb"` / `"ab"`
/// strings of the C library: the caller should not have to know `fopen`'s
/// spelling to say "read only".
pub enum OpenMode {
    Read,
    Write,
    Append,
}

/// Where a `seek` offset is measured from.
pub enum SeekFrom {
    Start,
    Current,
    End,
}

/// The owner of an open file, and the surface every file action is called on:
/// exactly one of these is dropped per `open`, and the destructor is what closes
/// it. It is a `Drop` type and therefore not copyable, so the value that
/// closes is always the value `open` handed back.
pub struct File {
    record: *mut U8,
}

impl Drop for File {
    /// Closes what is still open. Idempotent against `close`: the record knows.
    fn drop(move self) -> Void {
        let status: Int = release_record(self.record)
        return
    }
}

impl File {
    /// Whether the handle is usable. This is a diagnostic now, not the failure
    /// report: every other method says `Err(<operation>)` on a handle that is
    /// not open, and `open` never hands one back.
    pub fn is_open(&self) -> Bool {
        let empty: *mut U8 = none
        if self.record == empty {
            return false
        }
        return record_is_open(self.record)
    }

    /// Reads at most `capacity` bytes into `buffer` and reports how many were
    /// read: `0` at end of file, `Err(IoError.Read)` when the file is not
    /// open, `capacity` is negative, or the read itself failed. `buffer` must
    /// hold at least `capacity` bytes; the bytes past the reported count are
    /// left untouched.
    pub fn read(&self, buffer: *mut U8, capacity: Int) -> Result[Int, IoError] {
        if capacity < 0 {
            return Result.Err(IoError.Read)
        }
        if !self.is_open() {
            return Result.Err(IoError.Read)
        }
        let handle = record_handle(self.record)
        if capacity >= POOL_MIN_BYTES {
            var work: ReadWork = ReadWork { crt: handle, buffer: buffer, capacity: capacity, taken: 0 }
            let work_ptr: *mut ReadWork = unsafe {
                (&work) as *mut ReadWork
            }
            let outcome: Int = run_pooled_read(work_ptr)
            if outcome == POOL_UNAVAILABLE {
                // The blocking pool could not take the job: run synchronously.
            } else {
                if outcome < 0 {
                    return Result.Err(IoError.Read)
                }
                return Result.Ok(outcome)
            }
        }
        let taken: Int = fread(buffer, 1, capacity, handle)
        if taken < 0 {
            return Result.Err(IoError.Read)
        }
        return Result.Ok(taken)
    }

    /// Writes all of `contents` and reports the byte count, or
    /// `Err(IoError.Write)` when the file is not open or the write is short. A
    /// short write is a failure: the caller asked for the whole string, so a
    /// partial one is not a result it can use.
    pub fn write(&self, contents: String) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Write)
        }
        let length = contents.len()
        let base = contents.cell()
        let handle = record_handle(self.record)
        if length >= POOL_MIN_BYTES {
            var work: WriteWork = WriteWork { crt: handle, base: base, length: length, written: 0 }
            let work_ptr: *mut WriteWork = unsafe {
                (&work) as *mut WriteWork
            }
            let outcome: Int = run_pooled_write(work_ptr)
            if outcome != POOL_UNAVAILABLE {
                // A pool failure and a short write both fail `write` the same way.
                if outcome != length {
                    return Result.Err(IoError.Write)
                }
                return Result.Ok(outcome)
            }
            // The blocking pool could not take the job: run synchronously.
        }
        let written: Int = fwrite(base, 1, length, handle)
        if written != length {
            return Result.Err(IoError.Write)
        }
        return Result.Ok(written)
    }

    /// Moves the position to `offset` measured from `from` and returns the new
    /// absolute position, or `Err(IoError.Seek)` when the file is not open or
    /// is not seekable. One function rather than `seek` plus `tell`: the
    /// position after a successful seek is the position the caller asked about.
    pub fn seek(&self, offset: Int, from: SeekFrom) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Seek)
        }
        let handle = record_handle(self.record)
        let moved: Int = _fseeki64(handle, offset, whence_of(from))
        if moved != 0 {
            return Result.Err(IoError.Seek)
        }
        let here: Int = _ftelli64(handle)
        if here < 0 {
            return Result.Err(IoError.Seek)
        }
        return Result.Ok(here)
    }

    /// Size in bytes, or `Err(IoError.Seek)` when the file is not open or is
    /// not seekable — sizing a file is two seeks, so it reports the operation
    /// that failed. The position is restored, so `size` can be asked at any
    /// point without disturbing a read or write in progress.
    pub fn size(&self) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Seek)
        }
        let handle = record_handle(self.record)
        let here: Int = _ftelli64(handle)
        if here < 0 {
            return Result.Err(IoError.Seek)
        }
        let to_end: Int = _fseeki64(handle, 0, 2)
        if to_end != 0 {
            return Result.Err(IoError.Seek)
        }
        let end: Int = _ftelli64(handle)
        let restored: Int = _fseeki64(handle, here, 0)
        if restored != 0 {
            return Result.Err(IoError.Seek)
        }
        if end < 0 {
            return Result.Err(IoError.Seek)
        }
        return Result.Ok(end)
    }

    /// Releases the handle now instead of at the end of the scope. `Ok(0)` on
    /// success, including when the record is already released; `Err(IoError.Close)`
    /// when `fclose` itself failed. `move self` makes a second `close` on the
    /// same binding a compile time error, and the record makes the destructor's
    /// later release a no-op.
    pub fn close(move self) -> Result[Int, IoError] {
        return release_result(self.record)
    }
}

/// The one constructor. `Ok(File)` on success, `Err(IoError.Open)` when the
/// path cannot be converted, cannot be opened, or the handle record cannot be
/// allocated. There is no half built `File`: a caller never has to interrogate
/// the result of a failed open.
pub fn open(path: String, mode: OpenMode) -> Result[File, IoError] {
    let empty: *mut U8 = none
    let no_units: *mut U16 = none
    let path_copy = w_path(path)
    if path_copy == no_units {
        return Result.Err(IoError.Open)
    }
    let mode_copy = w_string(mode_text(mode))
    if mode_copy == no_units {
        free(path_copy as *mut U8)
        return Result.Err(IoError.Open)
    }
    let handle: *mut U8 = _wfopen(path_copy, mode_copy)
    free(path_copy as *mut U8)
    free(mode_copy as *mut U8)
    if handle == empty {
        return Result.Err(IoError.Open)
    }
    let record = record_new(handle)
    if record == empty {
        let closed = fclose(handle)
        return Result.Err(IoError.Open)
    }
    return Result.Ok(File { record: record })
}

/// Releases `file` early and returns the status. The destructor already closes a
/// `File` at the end of its scope, so this is only for callers that want the
/// close's status as a value. `defer file.close()` releases at the end of the
/// scope as well; it just discards the status.
pub fn close_file(file: File) -> Result[Int, IoError] {
    return file.close()
}

/// Writes `contents` to `path`, replacing whatever was there. `Ok(bytes
/// written)`, or `Err(<operation>)` when the file cannot be opened, the write
/// is short, or the close fails. `open` + `write` + `close`, spelled once.
pub fn write_file(path: String, contents: String) -> Result[Int, IoError] {
    let file: File = open(path, OpenMode.Write)?
    let written: Int = file.write(contents)?
    // The destructor would close, but this wrapper's result is the close's status
    // as well, so it closes early and reads it.
    let closed: Int = file.close()?
    return Result.Ok(written)
}

/// Reads the whole of `path` into a `String`: `Ok(contents)` with the
/// **byte count** as the `String`'s length (`0` for an empty file), or
/// `Err(<operation>)` when the file cannot be opened, sized, allocated or read.
/// The distinction that used to matter — `0` a successful empty read, `-1` the
/// only failure — is now `Ok("")` against an `Err`, which no caller can mix
/// up. The buffer is allocated here and ownership passes to the returned value;
/// release it with `free_string` when it is no longer needed.
pub fn read_file(path: String) -> Result[String, IoError] {
    // Every early return here leaves `file` in scope, so the destructor closes it:
    // this function does not spell `close` once.
    let file: File = open(path, OpenMode.Read)?
    let size: Int = file.size()?
    let block: *mut U8 = malloc(size + 1)
    let empty: *mut U8 = none
    if block == empty {
        return Result.Err(IoError.Alloc)
    }
    let taken: Int = file.read(block, size)?
    if taken != size {
        free(block)
        return Result.Err(IoError.Read)
    }
    let stop: *mut U8 = unsafe {
        block + size
    }
    unsafe {
        *stop = 0;
    }
    return Result.Ok(take_string(block, size))
}

/// Whether `path` names something the filesystem can reach. A directory counts:
/// this answers "is there an entry here", not "is there a regular file", and
/// `File.size` is what separates the two.
pub fn exists(path: String) -> Bool {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return false
    }
    let present: Int = _waccess(path_copy, 0)
    free(path_copy as *mut U8)
    if present == 0 {
        return true
    }
    return false
}

/// Deletes `path`. `Ok(())` on success, `Err(IoError.Remove)` when the file is
/// absent or cannot be removed.
pub fn remove_file(path: String) -> Result[Void, IoError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.Remove)
    }
    let status: Int = _wremove(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(IoError.Remove)
    }
    return Result.Ok(())
}

/// Renames `from` to `to`. `Ok(())` on success, `Err(IoError.Rename)` on
/// failure.
pub fn rename_file(from: String, to: String) -> Result[Void, IoError] {
    let from_copy = w_path(from)
    let to_copy = w_path(to)
    let empty: *mut U16 = none
    if from_copy == empty {
        free(to_copy as *mut U8)
        return Result.Err(IoError.Rename)
    }
    if to_copy == empty {
        free(from_copy as *mut U8)
        return Result.Err(IoError.Rename)
    }
    let status: Int = _wrename(from_copy, to_copy)
    free(from_copy as *mut U8)
    free(to_copy as *mut U8)
    if status != 0 {
        return Result.Err(IoError.Rename)
    }
    return Result.Ok(())
}

/// Creates the directory `path`. `Ok(())` on success, `Err(IoError.CreateDir)`
/// on failure. The parent must already exist: this does not create intermediate
/// directories.
pub fn create_dir(path: String) -> Result[Void, IoError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.CreateDir)
    }
    let status: Int = _wmkdir(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(IoError.CreateDir)
    }
    return Result.Ok(())
}

/// Removes the empty directory `path`. `Ok(())` on success,
/// `Err(IoError.RemoveDir)` on failure.
pub fn remove_dir(path: String) -> Result[Void, IoError] {
    let path_copy = w_path(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.RemoveDir)
    }
    let status: Int = _wrmdir(path_copy)
    free(path_copy as *mut U8)
    if status != 0 {
        return Result.Err(IoError.RemoveDir)
    }
    return Result.Ok(())
}

/// Joins `parent` and `child` into one path with exactly one separator
/// between them.
///
/// Both sides are normalised, because a caller that already has a separator on
/// either boundary should not have to know this function exists:
///
/// - `parent` may arrive with a trailing `/` or, on Windows, a trailing `\`;
///   either is reused rather than doubled (`"a/"` + `"b"` is `"a/b"`).
/// - `child` may arrive with a leading separator; the run of them is dropped
///   (`"a"` + `"/b"` is `"a/b"`, not `"a//b"`).
/// - An empty `parent` yields `child` unchanged, and an empty `child` yields
///   `parent` unchanged — with no added separator, because a trailing
///   separator names a directory that may not exist.
///
/// `String.concat` composes the pieces; this function is the one place that
/// knows the separator rules, so a caller never hardcodes a whole path. The
/// result is a heap `String`; release it with `free_string`. A failed
/// allocation yields the empty string.
pub fn join_path(parent: String, child: String) -> String {
    let parent_width: Int = parent.len()
    let child_width: Int = child.len()
    // Drop the child's leading separators: the separator inserted below stands
    // in for them, and none is inserted at all when either side is empty.
    var child_start: Int = 0
    while child_start < child_width && is_separator_byte(unwrap_or(child.byte_at(child_start), 0 - 1)) {
        child_start = child_start + 1
    }
    let tail_width: Int = child_width - child_start
    // Both empty-side cases still hand back a fresh block, so a caller can
    // release the result unconditionally, exactly as before.
    if parent_width == 0 {
        return child.slice(child_start, child_width)
    }
    if tail_width == 0 {
        return parent.slice(0, parent_width)
    }
    // `concat` allocates, so each intermediate is released as soon as its bytes
    // are copied; the one-shot `malloc` this replaced never had an intermediate.
    let tail: String = child.slice(child_start, child_width)
    var separator: String = "/"
    var separator_width: Int = 1
    if is_separator_byte(unwrap_or(parent.byte_at(parent_width - 1), 0 - 1)) {
        separator = ""
        separator_width = 0
    }
    let head: String = parent.concat(separator)
    let joined: String = head.concat(tail)
    free_string(head)
    free_string(tail)
    // `concat` reports a failed allocation as the empty string, so a result
    // shorter than the sum of its parts did not copy: report the empty block the
    // byte-by-byte version reported rather than a silently truncated path.
    if joined.len() != parent_width + separator_width + tail_width {
        free_string(joined)
        let empty: *mut U8 = none
        return take_string(empty, 0)
    }
    return joined
}

/// Releases a `String` that `read_file` or `join_path` allocated. `0` = freed
/// (or the `String` is empty); a non-zero status means the release was
/// **refused** and the memory was not touched: the `String` is not a heap block
/// of this process (a literal, for instance — literals live in the module's
/// read only data), or it was already released.
///
/// Why the gate exists: freeing a literal's static pointer used to corrupt the
/// UCRT heap and kill the process with 0xC0000374 before this function could
/// return anything. The check is `std.memory.block_is_owned`; its Chinese
/// comment carries the rationale and the two limits (Win32 only; ABA is not
/// detected). Call sites that do not check the status keep working: they just
/// no longer crash.
pub fn free_string(text: String) -> Int {
    let base: *mut U8 = text.cell() as *mut U8
    let empty: *mut U8 = none
    if base == empty {
        return 0
    }
    // 闸门：返回值 1 才表示"本进程堆的存活块"。查不出来就拒绝并原样返回，
    // 不碰这块内存（fail-closed）——对字面量/已释放块做 free 会让 UCRT 堆
    // 0xC0000374 直接带走进程，比"多返回一个错误码"糟得多。
    let owned: Int = block_is_owned(base)
    if owned == 0 {
        return 1
    }
    free(base)
    return 0
}

/// Converts `text` (UTF-8 bytes, no terminator) into a freshly allocated
/// UTF-16 block with a NUL unit, the shape every `_w` entry point wants. The
/// caller owns the block and releases it with `release_wide`.
///
/// `65001` is `CP_UTF8` and `0` is `MB_ERR_INVALID_CHARS`'s absence: a byte
/// that is not valid UTF-8 becomes `U+FFFD` rather than failing the call, so a
/// malformed path is a path the filesystem rejects, not a null pointer.
fn w_string(text: String) -> *mut U16 {
    let length = text.len()
    let base = text.cell()
    let units: Int = length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return raw
    }
    let written: Int = MultiByteToWideChar(65001, 0, base, length, raw, units)
    let stop: *mut U16 = unsafe {
        raw + written
    }
    unsafe {
        *stop = 0;
    }
    return raw
}

/// The prefix `w_path` must prepend to `text`, in UTF-16 units, or `0` when
/// `text` goes to the wide entry points unchanged. The extended-length prefix
/// (`\\?\`) is what lifts the 260 character `MAX_PATH` limit on the Win32 APIs
/// behind the `_w` CRT entry points, but it also turns off path normalization,
/// so it is only added to absolute paths long enough to trip the limit:
/// drive-rooted paths get `\\?\` (4 units) and UNC paths (`\\server\share\...`)
/// get `\\?\UNC\` with the two leading separators dropped (8 units). A path
/// that already carries a `\\?\` or `\\.\` prefix is left alone: prefixing it
/// again would produce `\\?\\\?\...`, which Win32 rejects. Everything shorter
/// than 240 bytes stays exactly as it was, including every relative path.
fn extended_prefix_units(text: String) -> Int {
    let length: Int = text.len()
    if length < 240 {
        return 0
    }
    let first: Int = unwrap_or(text.byte_at(0), 0 - 1)
    let second: Int = unwrap_or(text.byte_at(1), 0 - 1)
    if is_separator_byte(first) && is_separator_byte(second) {
        let third: Int = unwrap_or(text.byte_at(2), 0 - 1)
        if third == 63 {
            return 0
        }
        if third == 46 {
            return 0
        }
        return 8
    }
    if is_ascii_letter_byte(first) {
        let colon: Int = unwrap_or(text.byte_at(1), 0 - 1)
        let third: Int = unwrap_or(text.byte_at(2), 0 - 1)
        if colon == 58 && is_separator_byte(third) {
            return 4
        }
    }
    return 0
}

/// ASCII `A`-`Z` or `a`-`z`: the drive letter test in `extended_prefix_units`.
fn is_ascii_letter_byte(value: Int) -> Bool {
    if value >= 65 && value <= 90 {
        return true
    }
    if value >= 97 && value <= 122 {
        return true
    }
    return false
}

/// Writes the prefix of `units` UTF-16 units into a block that already has room
/// for it. `units` is only ever 4 or 8 (`0` means "no prefix" and leaves the
/// block untouched). The prefix is ASCII, so it is written a UTF-16 code unit
/// at a time: that keeps `w_path`'s conversion start position exact without a
/// second copy or an array literal.
fn write_extended_prefix(raw: *mut U16, units: Int) {
    if units >= 4 {
        let backslash: U16 = 92 as U16
        let question: U16 = 63 as U16
        let slot0: *mut U16 = raw
        let slot1: *mut U16 = unsafe {
            raw + 1
        }
        let slot2: *mut U16 = unsafe {
            raw + 2
        }
        let slot3: *mut U16 = unsafe {
            raw + 3
        }
        unsafe {
            *slot0 = backslash;
        }
        unsafe {
            *slot1 = backslash;
        }
        unsafe {
            *slot2 = question;
        }
        unsafe {
            *slot3 = backslash;
        }
    }
    if units == 8 {
        let upper_u: U16 = 85 as U16
        let upper_n: U16 = 78 as U16
        let upper_c: U16 = 67 as U16
        let slot4: *mut U16 = unsafe {
            raw + 4
        }
        let slot5: *mut U16 = unsafe {
            raw + 5
        }
        let slot6: *mut U16 = unsafe {
            raw + 6
        }
        let slot7: *mut U16 = unsafe {
            raw + 7
        }
        unsafe {
            *slot4 = upper_u;
        }
        unsafe {
            *slot5 = upper_n;
        }
        unsafe {
            *slot6 = upper_c;
        }
        unsafe {
            *slot7 = backslash;
        }
    }
}

/// Converts the `/` separators of a prefixed path in place. Ordinary Win32
/// paths accept `/` and `\\` alike, but the `\\?\` form reads every remaining
/// character literally, so a path that used to work with `/` would become an
/// invalid one once extended. Rewriting the separators is what Rust's
/// `std::fs` does when it builds a verbatim path; here it runs once over the
/// block `w_path` just converted, so only prefixed paths pay for it.
fn normalize_extended_separators(target: *mut U16, units: Int) {
    let backslash: U16 = 92 as U16
    var index: Int = 0
    while index < units {
        let slot: *mut U16 = unsafe {
            target + index
        }
        let value: U16 = unsafe {
            *slot
        }
        let widened: Int = value as Int
        if widened == 47 {
            unsafe {
                *slot = backslash;
            }
        }
        index = index + 1
    }
}

/// `w_string` plus the extended-length prefix for long absolute paths: the one
/// conversion every path-taking entry point in this package uses. The rule is
/// in `extended_prefix_units`; a UNC path loses its two leading separators
/// because the `\\?\UNC\` prefix ends in a separator of its own.
fn w_path(text: String) -> *mut U16 {
    let length: Int = text.len()
    let base: *const U8 = text.cell()
    let prefix: Int = extended_prefix_units(text)
    var skip: Int = 0
    if prefix == 8 {
        skip = 2
    }
    let source_length: Int = length - skip
    let units: Int = prefix + source_length + 1
    let raw: *mut U16 = malloc(units * 2) as *mut U16
    let empty: *mut U16 = none
    if raw == empty {
        return raw
    }
    write_extended_prefix(raw, prefix)
    let target: *mut U16 = unsafe {
        raw + prefix
    }
    let source: *const U8 = unsafe {
        base + skip
    }
    let written: Int = MultiByteToWideChar(65001, 0, source, source_length, target, source_length + 1)
    if prefix != 0 {
        normalize_extended_separators(target, written)
    }
    let stop: *mut U16 = unsafe {
        target + written
    }
    unsafe {
        *stop = 0;
    }
    return raw
}

/// `/` or `\`; the only two bytes this package treats as a path separator.
fn is_separator_byte(value: Int) -> Bool {
    if value == 47 {
        return true
    }
    if value == 92 {
        return true
    }
    return false
}

/// Builds a `String` that owns `block`. The length is passed rather than
/// measured so the raw bytes of a file need not be text: the value is a record
/// of pointer and length, and nothing is validated or copied.
fn take_string(block: *mut U8, length: Int) -> String {
    var out: String = "x"
    let field: *mut *mut U8 = unsafe {
        (&out) as *mut *mut U8
    }
    unsafe {
        *field = block;
    }
    let length_slot: *mut *mut U8 = unsafe {
        field + 1
    }
    let length_address: *mut Int = unsafe {
        length_slot as *mut Int
    }
    unsafe {
        *length_address = length;
    }
    return out
}

/// The `fopen` mode string for a mode. `OpenMode` exists so that callers do
/// not write these, not so that they stop being written somewhere.
fn mode_text(mode: OpenMode) -> String {
    return match mode {
        OpenMode.Read => "rb",
        OpenMode.Write => "wb",
        OpenMode.Append => "ab",
    }
}

/// The `fseek` origin for a `SeekFrom`. `0` / `1` / `2` are `SEEK_SET`,
/// `SEEK_CUR` and `SEEK_END`, and are the only place these numbers appear.
fn whence_of(from: SeekFrom) -> Int {
    return match from {
        SeekFrom.Start => 0,
        SeekFrom.Current => 1,
        SeekFrom.End => 2,
    }
}

/// The handle record: `{ handle: *mut U8, open: Int }` at a fixed layout,
/// `16` bytes on this ABI. One `File` owns it, so "is this handle still
/// open" has exactly one answer: the record's.
fn record_new(handle: *mut U8) -> *mut U8 {
    let record: *mut U8 = malloc(16)
    let empty: *mut U8 = none
    if record == empty {
        return record
    }
    let handle_slot: *mut *mut U8 = unsafe {
        record as *mut *mut U8
    }
    unsafe {
        *handle_slot = handle;
    }
    set_open_field(record, 1)
    return record
}

fn record_handle(record: *mut U8) -> *mut U8 {
    let handle_slot: *const *mut U8 = unsafe {
        record as *const *mut U8
    }
    return unsafe {
        *handle_slot
    }
}

fn record_is_open(record: *mut U8) -> Bool {
    let open_slot: *const Int = unsafe {
        record as *const Int + 1
    }
    let flag: Int = unsafe {
        *open_slot
    }
    return flag == 1
}

/// Marks the record closed and returns the handle to close, or the null handle
/// when it was already closed. Reading the flag and clearing it happen in this
/// one function so the "was it open" decision has a single implementation.
fn record_claim(record: *mut U8) -> *mut U8 {
    if !record_is_open(record) {
        let empty: *mut U8 = none
        return empty
    }
    set_open_field(record, 0)
    return record_handle(record)
}

/// Closes what is still open in `record` and reports the `fclose` status: `0`
/// when it closed, when it was already closed, or when there is no record.
/// This is the one body behind both `File`'s destructor and `close`: the
/// "was it open" decision is `record_claim`'s, so the two cannot both close.
fn release_record(record: *mut U8) -> Int {
    let empty: *mut U8 = none
    if record == empty {
        return 0
    }
    let handle: *mut U8 = record_claim(record)
    if handle == empty {
        return 0
    }
    let status: Int = fclose(handle)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// `release_record` with the `fclose` status spelled as `Result`: the public
/// `close` paths want to know whether the close itself failed, and the
/// destructor does not (it has nowhere to report to).
fn release_result(record: *mut U8) -> Result[Int, IoError] {
    let status: Int = release_record(record)
    if status != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}

fn set_open_field(record: *mut U8, flag: Int) {
    let open_slot: *mut Int = unsafe {
        record as *mut Int + 1
    }
    unsafe {
        *open_slot = flag;
    }
}

// ============================================================================
// File 的协作式大 IO（S4.5）
//
// `File.read` / `File.write` 在单次请求 >= `POOL_MIN_BYTES`（64 KiB）时不再
// 在调用 fiber 上直接跑 CRT：把这次调用的借用（`FILE*`、缓冲区、长度）装进
// 栈上的 work 描述，交给 `std.task.spawn_blocking` 的受控 worker 线程执行
// `fread`/`fwrite`，owner fiber 在 `std.task.join_blocking` 上让出。这样别的
// fiber（ticker、第二个 reader）不会被一次慢盘读拖住；join 返回后 work 描述
// 仍在当前栈帧上，借用只覆盖这一次调用。
//
// 几条硬约束：
// - work 描述是 locals 且没有 `Drop`（只有裸指针和计数）：worker 里挂起或
//   析构都不安全，所以池化路径的借用必须能用一个不含析构的栈值表达。
// - 池子不可用（`spawn_blocking` 返回 0）：退回同步路径，返回值和老实现
//   完全一样；join 失败：报对应操作错误。绝不悬空等待。
// - `close` / `Drop` / `fclose` 永不走池：析构函数里不能挂起 fiber，而且
//   `fclose` 只 flush 一个 CRT 缓冲区（本包也没有 `flush` 方法）。
// - 同一个 `File` 被多个 fiber 借用：CRT 对单个 `FILE*` 的每次调用加锁，
//   所以不是 UB，但文件位置和缓冲区会交错。约定"一个 File 同时只有一个在途
//   读写"（见文件头 Frontier 段）；要并发读就再 `open` 一个 `File`。
// ============================================================================

/// 一次池化 `fread` 的借用描述：`crt` / `buffer` / `capacity` 在 worker 执行
/// 期间有效，`taken` 由 worker 写回。三个借用字段都在 `fread` 返回后失效。
struct ReadWork {
    crt: *mut U8,
    buffer: *mut U8,
    capacity: Int,
    taken: Int,
}

/// 一次池化 `fwrite` 的借用描述；`base` / `length` 只在 worker 执行期间有效。
struct WriteWork {
    crt: *mut U8,
    base: *const U8,
    length: Int,
    written: Int,
}

/// worker 线程上执行的 `fread`：只碰 work 描述里的借用，不碰 fiber 状态。
fn read_on_worker(env: *mut U8) -> Void {
    let work: *mut ReadWork = env as *mut ReadWork
    let crt: *mut U8 = unsafe {
        (*work).crt
    }
    let buffer: *mut U8 = unsafe {
        (*work).buffer
    }
    let capacity: Int = unsafe {
        (*work).capacity
    }
    let taken: Int = fread(buffer, 1, capacity, crt)
    unsafe {
        (*work).taken = taken;
    }
}

/// worker 线程上执行的 `fwrite`；语义与同步路径逐字节相同。
fn write_on_worker(env: *mut U8) -> Void {
    let work: *mut WriteWork = env as *mut WriteWork
    let crt: *mut U8 = unsafe {
        (*work).crt
    }
    let base: *const U8 = unsafe {
        (*work).base
    }
    let length: Int = unsafe {
        (*work).length
    }
    let written: Int = fwrite(base, 1, length, crt)
    unsafe {
        (*work).written = written;
    }
}

/// 派发一次池化读并等它完成：成功返回 `fread` 读到的字节数，池子不可用返回
/// `POOL_UNAVAILABLE`（调用方退回同步路径），join 失败返回 `POOL_FAILED`。
fn run_pooled_read(work: *mut ReadWork) -> Int {
    let job: Int = spawn_blocking(read_on_worker, work as *mut U8)
    if job == 0 {
        return POOL_UNAVAILABLE
    }
    let status: Int = join_blocking(job)
    if status != 0 {
        return POOL_FAILED
    }
    let taken: Int = unsafe {
        (*work).taken
    }
    return taken
}

/// 派发一次池化写并等它完成：成功返回 `fwrite` 写到的字节数，其余同
/// [`run_pooled_read`]。
fn run_pooled_write(work: *mut WriteWork) -> Int {
    let job: Int = spawn_blocking(write_on_worker, work as *mut U8)
    if job == 0 {
        return POOL_UNAVAILABLE
    }
    let status: Int = join_blocking(job)
    if status != 0 {
        return POOL_FAILED
    }
    let written: Int = unsafe {
        (*work).written
    }
    return written
}

// ============================================================================
// AsyncFile（S4.3）
//
// 与 `File` 并列的第二种文件面：同样的 `{handle, open}` 记录、同样的
// `Result[_, IoError]` 约定、同样的"析构函数关闭"生命周期，但每个操作都走
// 运行时的 `qlrt_io_*`，而不是 C stdio。记录形状刻意与 `File` 相同，
// 所以 `record_claim` / `record_is_open` / `set_open_field` 直接复用：
// "第二次 close 什么都不做" 仍然只有一处实现。
//
// 为什么是加法而不是替换：`File` 的 `fopen` 面在 24 个 stdlib 测试上有冻结
// 的语义，S4.3 不重写它；`AsyncFile` 是给并发读写用的新面，旧代码零改动。
// ============================================================================

/// 运行时文件对象的拥有者：与 [`File`] 同一个生命周期形状（一个 `open` 对应
/// 一个析构），但句柄由 `qlrt_io_*` 管理，`Drop` 调 `qlrt_io_close`。
///
/// 在 Windows 上，`read`/`write` 遇到 `ERROR_IO_PENDING` 时会把当前 fiber
/// 挂起并交给调度器去完成端口收包；其它 fiber 照常运行，所以一个慢管道
/// 不会阻塞整个程序。非 Windows 平台同样可用，只是操作同步完成。
pub struct AsyncFile {
    record: *mut U8,
}

impl Drop for AsyncFile {
    /// 关闭仍然打开的运行时文件对象。和 [`File`] 一样，记录里的 `open` 标志
    /// 让"析构 + `close`"只关一次：先跑的那个赢。
    fn drop(move self) -> Void {
        let status: Int = async_release_record(self.record)
        return
    }
}

impl AsyncFile {
    /// 句柄是否还可用。诊断用；每个会失败的方法本身也返回 `Err`。
    pub fn is_open(&self) -> Bool {
        let empty: *mut U8 = none
        if self.record == empty {
            return false
        }
        return record_is_open(self.record)
    }

    /// 从当前文件位置读至多 `capacity` 字节；返回字节数（`0` = 文件末尾），
    /// 失败返回 `Err(IoError.Read)`，被取消返回 `Err(IoError.Cancelled)`。
    /// `buffer` 至少要有 `capacity` 字节；超出返回值的部分不被改动。
    pub fn read(&self, buffer: *mut U8, capacity: Int) -> Result[Int, IoError] {
        if capacity < 0 {
            return Result.Err(IoError.Read)
        }
        if !self.is_open() {
            return Result.Err(IoError.Read)
        }
        let handle = record_handle(self.record)
        let taken: Int = qlrt_io_read(handle, buffer, capacity)
        return async_status(taken, IoError.Read)
    }

    /// 写入 `contents` 的全部字节并返回字节数；短写、句柄不可用返回
    /// `Err(IoError.Write)`，被取消返回 `Err(IoError.Cancelled)`。
    pub fn write(&self, contents: String) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Write)
        }
        let length = contents.len()
        let base = contents.cell()
        let handle = record_handle(self.record)
        let written: Int = qlrt_io_write(handle, base, length)
        if written < 0 {
            return async_status(written, IoError.Write)
        }
        if written != length {
            // 短写在同步后端也可能发生（磁盘满），运行时的约定是"返回写了多少"，
            // 而这里的公开约定是"要么全写，要么报错"——与 `File.write` 一致。
            return Result.Err(IoError.Write)
        }
        return Result.Ok(written)
    }

    /// 把位置移到 `offset`（相对 `from`）并返回新的绝对位置，失败返回
    /// `Err(IoError.Seek)`。
    pub fn seek(&self, offset: Int, from: SeekFrom) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Seek)
        }
        let handle = record_handle(self.record)
        let moved: Int = qlrt_io_seek(handle, offset, whence_of(from))
        return async_status(moved, IoError.Seek)
    }

    /// 文件字节数；失败返回 `Err(IoError.Seek)`（与 `File.size` 同一个错误
    /// 变体：它是一次定位查询）。
    pub fn size(&self) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Seek)
        }
        let handle = record_handle(self.record)
        let bytes: Int = qlrt_io_size(handle)
        return async_status(bytes, IoError.Seek)
    }

    /// 把缓冲刷到设备；`Ok(())` 或 `Err(IoError.Write)`。
    pub fn flush(&self) -> Result[Void, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Write)
        }
        let handle = record_handle(self.record)
        let status: Int = qlrt_io_flush(handle)
        if status < 0 {
            return Result.Err(IoError.Write)
        }
        return Result.Ok(())
    }

    /// 该对象上在途的异步操作数。诊断/测试用：同步后端恒为 `0`，IOCP 后端在
    /// 一次 `read`/`write` 挂起时为 `1`。
    pub fn pending(&self) -> Int {
        if !self.is_open() {
            return 0
        }
        let handle = record_handle(self.record)
        return qlrt_io_pending(handle)
    }

    /// 取消该对象上全部在途操作。被取消的调用以 `Err(IoError.Cancelled)` 返回；
    /// `Ok(())` 表示请求已提交（没有在途操作时也算成功）。
    pub fn cancel(&self) -> Result[Void, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Cancelled)
        }
        let handle = record_handle(self.record)
        let status: Int = qlrt_io_cancel(handle)
        if status < 0 {
            return Result.Err(IoError.Cancelled)
        }
        return Result.Ok(())
    }

    /// 立即释放运行时文件对象，返回 `Ok(0)`（已释放也是成功）或
    /// `Err(IoError.Close)`。`move self` 让同一绑定上的第二次 `close` 变成
    /// 编译错误，记录让析构函数的释放变成空操作。
    pub fn close(move self) -> Result[Int, IoError] {
        return async_release_result(self.record)
    }
}

/// 异步面的唯一构造器：`Ok(AsyncFile)`，或 `Err(IoError.Open)`（路径无法
/// 转换、设备打开失败、记录分配失败）。
pub fn async_open(path: String, mode: OpenMode) -> Result[AsyncFile, IoError] {
    let empty: *mut U8 = none
    let no_units: *mut U16 = none
    let path_copy = w_path(path)
    if path_copy == no_units {
        return Result.Err(IoError.Open)
    }
    let handle: *mut U8 = qlrt_io_open(path_copy, async_mode_code(mode))
    free(path_copy as *mut U8)
    if handle == empty {
        return Result.Err(IoError.Open)
    }
    let record = record_new(handle)
    if record == empty {
        let closed: Int = qlrt_io_close(handle)
        return Result.Err(IoError.Open)
    }
    return Result.Ok(AsyncFile { record: record })
}

/// `open` + `write` 的异步版：`Ok(字节数)` 或 `Err(<operation>)`。用 `move
/// self` 之外的析构路径关闭，所以即使写失败也会关闭（`?` 提前返回，`file`
/// 离开作用域触发 `Drop`）。
pub fn async_write_file(path: String, contents: String) -> Result[Int, IoError] {
    let file: AsyncFile = async_open(path, OpenMode.Write)?
    let written: Int = file.write(contents)?
    return Result.Ok(written)
}

/// `open` + `size` + `read` 的异步版：`Ok(contents)`（`String` 长度 = 字节数，
/// 空文件是 `Ok("")`）或 `Err(<operation>)`。返回的 `String` 归调用方，用
/// `free_string` 释放。
pub fn async_read_file(path: String) -> Result[String, IoError] {
    let file: AsyncFile = async_open(path, OpenMode.Read)?
    let size: Int = file.size()?
    let block: *mut U8 = malloc(size + 1)
    let empty: *mut U8 = none
    if block == empty {
        return Result.Err(IoError.Alloc)
    }
    let taken: Int = file.read(block, size)?
    if taken != size {
        free(block)
        return Result.Err(IoError.Read)
    }
    let stop: *mut U8 = unsafe {
        block + size
    }
    unsafe {
        *stop = 0;
    }
    return Result.Ok(take_string(block, size))
}

/// 当前构建的 I/O 后端：`1` = IOCP reactor，`0` = 同步兜底。给示例/测试一个
/// 可断言的证据，而不是靠平台猜测。
pub fn async_backend() -> Int {
    return qlrt_io_backend()
}

/// 打开模式到运行时编码的映射：`0/1/2` 是 `qlrt_io_open` 的模式字，
/// 与运行时 `MODE_READ` / `MODE_WRITE` / `MODE_APPEND` 一一对应。
fn async_mode_code(mode: OpenMode) -> Int {
    return match mode {
        OpenMode.Read => 0,
        OpenMode.Write => 1,
        OpenMode.Append => 2,
    }
}

/// 把运行时的负返回码翻成公开的 `Result`：`-2` 是取消，其它负数按调用方
/// 给的操作名报错，非负数是成功值。
fn async_status(status: Int, operation: IoError) -> Result[Int, IoError] {
    if status == 0 - 2 {
        return Result.Err(IoError.Cancelled)
    }
    if status < 0 {
        return Result.Err(operation)
    }
    return Result.Ok(status)
}

/// `AsyncFile` 的析构体：`record_claim` 保证"先来的关闭"唯一，handle 交给
/// `qlrt_io_close` 释放。`0` = 已关闭/本来就没开。
fn async_release_record(record: *mut U8) -> Int {
    let empty: *mut U8 = none
    if record == empty {
        return 0
    }
    let handle: *mut U8 = record_claim(record)
    if handle == empty {
        return 0
    }
    let status: Int = qlrt_io_close(handle)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// `async_release_record` 的 `Result` 版本，供公开的 `close` 使用。
fn async_release_result(record: *mut U8) -> Result[Int, IoError] {
    let status: Int = async_release_record(record)
    if status != 0 {
        return Result.Err(IoError.Close)
    }
    return Result.Ok(0)
}
