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
// - Two types, because a destructor and repeated method calls cannot share one
//   value. A by-value receiver of a type with a destructor is a *move*
//   (`file.write(..)` then `file.size()` is "used after move"), and there is
//   no `&self` to fall back on. So:
//     * `File` is the **owner**: one binding, one destructor, no calls except
//       `close`. It is *not* copyable.
//     * `FileHandle` is the **view**: a copyable value carrying nothing but the
//       shared record pointer, and the one that has the calls. Reading a `pub`
//       field is a copy (not a move), so `file.handle.write(..)` does not
//       disturb the owner: any number of views can come and go, and the owner
//       still closes exactly once.
//   `FileHandle` has no destructor on purpose. Two of them holding one record
//   must not close twice; only the owner closes.
// - The record is the shared mutable state that makes "the second close touches
//   nothing" true: it holds `{ handle, open }`, and `record_claim` reads the
//   flag and clears it in one place. Whichever of the destructor and `close`
//   runs first wins; the other sees `open == 0` and does nothing.
// - The record is deliberately never freed. A `FileHandle` copied out of a `File`
//   can outlive the owner, and a freed record would answer `is_open()` by
//   reading released memory. Sixteen bytes per `open` stay alive instead, which
//   is the same trade the previous implementation made and is visible rather
//   than unsound.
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

use std.result.Result as Result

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

/// The calls of an open file, and a copyable value: it carries the shared record
/// pointer and nothing else. Copies are what make repeated calls possible, and
/// having no destructor is what makes them safe: closing twice is decided by the
/// record, not by how many views existed.
pub struct FileHandle {
    record: *mut U8,
}

impl FileHandle {
    /// Whether the handle is usable. This is a diagnostic now, not the failure
    /// report: every other method says `Err(<operation>)` on a handle that is
    /// not open, and `open` never hands one back.
    pub fn is_open(self) -> Bool {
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
    pub fn read(self, buffer: *mut U8, capacity: Int) -> Result[Int, IoError] {
        if capacity < 0 {
            return Result.Err(IoError.Read)
        }
        if !self.is_open() {
            return Result.Err(IoError.Read)
        }
        let handle = record_handle(self.record)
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
    pub fn write(self, contents: String) -> Result[Int, IoError] {
        if !self.is_open() {
            return Result.Err(IoError.Write)
        }
        let length = text_length(contents)
        let base = text_base(contents)
        let handle = record_handle(self.record)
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
    pub fn seek(self, offset: Int, from: SeekFrom) -> Result[Int, IoError] {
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
    pub fn size(self) -> Result[Int, IoError] {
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

    /// Releases the handle. `Ok(0)` on success, including when the handle is
    /// already released or was never open; `Err(IoError.Close)` when `fclose`
    /// itself failed. `move self` makes a second `close` on the same binding a
    /// compile time error, and the shared record makes a second `close` through
    /// another view a no-op.
    pub fn close(move self) -> Result[Int, IoError] {
        return release_result(self.record)
    }
}

/// The owner of an open file: exactly one of these is dropped per `open`, and the
/// destructor is what closes it. It is a `Drop` type and therefore not
/// copyable; `handle` is the copyable view that carries the calls.
pub struct File {
    handle: FileHandle,
}

impl Drop for File {
    /// Closes what is still open. Idempotent against `close`: the record knows.
    fn drop(move self) -> Void {
        let status: Int = release_record(self.handle.record)
        return
    }
}

impl File {
    /// Releases the handle now instead of at the end of the scope.
    /// `Ok(0)` on success, including when the handle is already released or was
    /// never open.
    pub fn close(move self) -> Result[Int, IoError] {
        return self.handle.close()
    }

    /// The view, for a consumer that wants it as a value. Declared `var self`
    /// because a by-value receiver of a `Drop` type moves the owner; that also
    /// makes this method the signature the dependency bridge learns
    /// `FileHandle`'s method forwarders from. Calling `file.handle` needs no
    /// call at all, which is why this is not the usual spelling.
    pub fn view(var self) -> FileHandle {
        return self.handle
    }
}

/// The one constructor. `Ok(File)` on success, `Err(IoError.Open)` when the
/// path cannot be converted, cannot be opened, or the handle record cannot be
/// allocated. There is no half built `File`: a caller never has to interrogate
/// the result of a failed open.
pub fn open(path: String, mode: OpenMode) -> Result[File, IoError] {
    let empty: *mut U8 = none
    let no_units: *mut U16 = none
    let path_copy = w_string(path)
    if path_copy == no_units {
        return Result.Err(IoError.Open)
    }
    let mode_copy = w_string(mode_text(mode))
    if mode_copy == no_units {
        let released = release_wide(path_copy)
        return Result.Err(IoError.Open)
    }
    let handle: *mut U8 = _wfopen(path_copy, mode_copy)
    let released_path = release_wide(path_copy)
    let released_mode = release_wide(mode_copy)
    if handle == empty {
        return Result.Err(IoError.Open)
    }
    let record = record_new(handle)
    if record == empty {
        let closed = fclose(handle)
        return Result.Err(IoError.Open)
    }
    return Result.Ok(File { handle: FileHandle { record: record } })
}

/// Closes through a view and returns the status: the same release as
/// `FileHandle.close`, spelled as a free function so `defer close_handle(file.handle)`
/// has a name. A `FileHandle` that other views still hold is fine: the record
/// decides, and it is closed once.
pub fn close_handle(handle: FileHandle) -> Result[Int, IoError] {
    return handle.close()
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
    let written: Int = file.handle.write(contents)?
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
    let size: Int = file.handle.size()?
    let block: *mut U8 = malloc(size + 1)
    let empty: *mut U8 = none
    if block == empty {
        return Result.Err(IoError.Alloc)
    }
    let taken: Int = file.handle.read(block, size)?
    if taken != size {
        let released = release(block)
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
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return false
    }
    let present: Int = _waccess(path_copy, 0)
    let released = release_wide(path_copy)
    if present == 0 {
        return true
    }
    return false
}

/// Deletes `path`. `Ok(0)` on success, `Err(IoError.Remove)` when the file is
/// absent or cannot be removed.
pub fn remove_file(path: String) -> Result[Int, IoError] {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.Remove)
    }
    let status: Int = _wremove(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return Result.Err(IoError.Remove)
    }
    return Result.Ok(0)
}

/// Renames `from` to `to`. `Ok(0)` on success, `Err(IoError.Rename)` on
/// failure.
pub fn rename_file(from: String, to: String) -> Result[Int, IoError] {
    let from_copy = w_string(from)
    let to_copy = w_string(to)
    let empty: *mut U16 = none
    if from_copy == empty {
        let released_to = release_wide(to_copy)
        return Result.Err(IoError.Rename)
    }
    if to_copy == empty {
        let released_from = release_wide(from_copy)
        return Result.Err(IoError.Rename)
    }
    let status: Int = _wrename(from_copy, to_copy)
    let released_from = release_wide(from_copy)
    let released_to = release_wide(to_copy)
    if status != 0 {
        return Result.Err(IoError.Rename)
    }
    return Result.Ok(0)
}

/// Creates the directory `path`. `Ok(0)` on success, `Err(IoError.CreateDir)`
/// on failure. The parent must already exist: this does not create intermediate
/// directories.
pub fn create_dir(path: String) -> Result[Int, IoError] {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.CreateDir)
    }
    let status: Int = _wmkdir(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return Result.Err(IoError.CreateDir)
    }
    return Result.Ok(0)
}

/// Removes the empty directory `path`. `Ok(0)` on success,
/// `Err(IoError.RemoveDir)` on failure.
pub fn remove_dir(path: String) -> Result[Int, IoError] {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return Result.Err(IoError.RemoveDir)
    }
    let status: Int = _wrmdir(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return Result.Err(IoError.RemoveDir)
    }
    return Result.Ok(0)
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
/// The language has no `String` concatenation, so without this every caller
/// would have to hardcode whole paths. The result is a heap `String`;
/// release it with `free_string`. A failed allocation yields the empty string.
pub fn join_path(parent: String, child: String) -> String {
    let parent_length = text_length(parent)
    let child_length = text_length(child)
    let parent_base = text_base(parent)
    let child_base = text_base(child)
    // Drop the child's leading separators: the separator inserted below replaces
    // them, and none is inserted at all when either side is empty.
    var child_start = 0
    while child_start < child_length && is_separator_byte(byte_or(child_base, child_start)) {
        child_start = child_start + 1
    }
    let child_width: Int = child_length - child_start
    var separator = 1
    if parent_length == 0 {
        separator = 0
    } else {
        if is_separator_byte(byte_or(parent_base, parent_length - 1)) {
            separator = 0
        }
    }
    if child_width == 0 {
        separator = 0
    }
    let total: Int = parent_length + child_width + separator
    let raw: *mut U8 = malloc(total + 1)
    let empty: *mut U8 = none
    if raw == empty {
        return take_string(empty, 0)
    }
    var index = 0
    while index < parent_length {
        let source_slot: *const U8 = unsafe {
            parent_base + index
        }
        let byte: U8 = unsafe {
            *source_slot
        }
        let target_slot: *mut U8 = unsafe {
            raw + index
        }
        unsafe {
            *target_slot = byte;
        }
        index = index + 1
    }
    if separator == 1 {
        let separator_slot: *mut U8 = unsafe {
            raw + parent_length
        }
        unsafe {
            *separator_slot = 47;
        }
    }
    var step = 0
    while step < child_width {
        let source_slot: *const U8 = unsafe {
            child_base + (child_start + step)
        }
        let byte: U8 = unsafe {
            *source_slot
        }
        let target_slot: *mut U8 = unsafe {
            raw + (parent_length + separator + step)
        }
        unsafe {
            *target_slot = byte;
        }
        step = step + 1
    }
    let stop: *mut U8 = unsafe {
        raw + total
    }
    unsafe {
        *stop = 0;
    }
    return take_string(raw, total)
}

/// Releases a `String` that `read_file` or `join_path` allocated. Calling it on
/// any other `String` (a literal, for instance) is the caller's mistake:
/// literals live in the module's read only data and are not heap blocks.
pub fn free_string(text: String) -> Int {
    let base: *mut U8 = text_base(text) as *mut U8
    let empty: *mut U8 = none
    if base == empty {
        return 0
    }
    let released = release(base)
    return 0
}

/// `free` returns `Void`, and a call statement that is not the last statement
/// of its block does not parse, so the release path goes through a helper that
/// yields a value the caller can bind.
fn release(block: *mut U8) -> Int {
    free(block)
    return 0
}

/// The `String` ABI is `{ i64 length, *U8 bytes }`; these two helpers are the
/// only places that read those fields as raw memory. A `&String` cast to
/// `*const *const U8` yields the byte pointer, and the same address read as a
/// `*const Int` yields the length slot. Both are read through `unsafe` and
/// returned as ordinary values, because lowering a deref inside a condition does
/// not parse.
fn text_length(text: String) -> Int {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    let length_slot: *const Int = unsafe {
        view as *const Int
    }
    let length_address: *const Int = unsafe {
        length_slot + 1
    }
    return unsafe {
        *length_address
    }
}

fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
}

/// Converts `text` (UTF-8 bytes, no terminator) into a freshly allocated
/// UTF-16 block with a NUL unit, the shape every `_w` entry point wants. The
/// caller owns the block and releases it with `release_wide`.
///
/// `65001` is `CP_UTF8` and `0` is `MB_ERR_INVALID_CHARS`'s absence: a byte
/// that is not valid UTF-8 becomes `U+FFFD` rather than failing the call, so a
/// malformed path is a path the filesystem rejects, not a null pointer.
fn w_string(text: String) -> *mut U16 {
    let length = text_length(text)
    let base = text_base(text)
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

/// `free` for a `w_string` block.
fn release_wide(block: *mut U16) -> Int {
    free(block as *mut U8)
    return 0
}

/// One byte of `base`, or `-1` when `base` is null. Used where a loop bound
/// already guarantees the index is in range.
fn byte_or(base: *const U8, index: Int) -> Int {
    let empty: *const U8 = none
    if base == empty {
        return 0 - 1
    }
    let cursor: *const U8 = unsafe {
        base + index
    }
    let loaded: U8 = unsafe {
        *cursor
    }
    return loaded as Int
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
/// `16` bytes on this ABI. It is shared by every copy of a `File`, so "is
/// this handle still open" has one answer no matter how many bindings hold it.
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

fn set_open_field(record: *mut U8, flag: Int) -> Int {
    let open_slot: *mut Int = unsafe {
        record as *mut Int + 1
    }
    unsafe {
        *open_slot = flag;
    }
    return 0
}
