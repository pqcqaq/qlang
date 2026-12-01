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
// - `open` is the only constructor. It cannot report failure as a value without
//   an `Option` (which does not cross a package boundary yet), so a failed open
//   returns a `File` whose `is_open()` is false: failure is a property of the
//   value, not a second return slot.
// - `close` is idempotent and is a `move self` method: closing the same
//   binding twice does not check, and closing a copy of a `File` is harmless.
//   That second guarantee is why the handle lives behind a small heap record
//   rather than in the `File` itself: `File` is a copyable aggregate, so two
//   bindings can hold the same handle, and only shared mutable state can make
//   "the second close touches nothing" true.
// - The record is deliberately not freed by `close`. Freeing it would make a
//   second close on a copy read released memory, which is worse than keeping
//   sixteen bytes alive. The record is exactly what an `impl Drop for File` will
//   release when destructors land; until then a `close` leaks one record.
//
// Conventions:
// - A byte count is the number of bytes transferred, `0` at end of file, and
//   `-1` on failure. A position is an absolute byte offset, or `-1` on failure.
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

extern "c" {
    fn _wfopen(path: *const U16, mode: *const U16) -> *mut U8;
    fn fwrite(bytes: *const U8, size: Int, count: Int, handle: *mut U8) -> Int;
    fn fread(bytes: *mut U8, size: Int, count: Int, handle: *mut U8) -> Int;
    fn fclose(handle: *mut U8) -> Int;
    fn _fseeki64(handle: *mut U8, offset: Int, origin: Int) -> Int;
    fn _ftelli64(handle: *mut U8) -> Int;
    fn _wremove(path: *const U16) -> Int;
    fn _wrename(old_path: *const U16, new_path: *const U16) -> Int;
    fn _wmkdir(path: *const U16) -> Int;
    fn _wrmdir(path: *const U16) -> Int;
    fn _waccess(path: *const U16, mode: Int) -> Int;
    fn MultiByteToWideChar(codepage: Int, flags: Int, source: *const U8, count: Int, target: *mut U16, capacity: Int) -> Int;
    fn malloc(size: Int) -> *mut U8;
    fn free(block: *mut U8);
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

/// An open file. Holding one is the only way to read or write, and it is the
/// value a destructor will eventually close. The record behind it is shared by
/// every copy, which is what makes a double `close` well defined.
pub struct File {
    record: *mut U8,
}

impl File {
    /// Whether the handle is usable. A failed `open` is a `File` that answers
    /// false here; every other method reports `-1` on such a value.
    pub fn is_open(self) -> Bool {
        let empty: *mut U8 = none
        if self.record == empty {
            return false
        }
        return record_is_open(self.record)
    }

    /// Reads at most `capacity` bytes into `buffer` and reports how many were
    /// read: `0` at end of file, `-1` when the file is not open or
    /// `capacity` is negative. `buffer` must hold at least `capacity` bytes;
    /// the bytes past the reported count are left untouched.
    pub fn read(self, buffer: *mut U8, capacity: Int) -> Int {
        if capacity < 0 {
            return 0 - 1
        }
        if !self.is_open() {
            return 0 - 1
        }
        let handle = record_handle(self.record)
        let taken: Int = fread(buffer, 1, capacity, handle)
        return taken
    }

    /// Writes all of `contents` and reports the byte count, or `-1` when the
    /// file is not open or the write is short. A short write is a failure: the
    /// caller asked for the whole string, so a partial one is not a result it
    /// can use.
    pub fn write(self, contents: String) -> Int {
        if !self.is_open() {
            return 0 - 1
        }
        let length = text_length(contents)
        let base = text_base(contents)
        let handle = record_handle(self.record)
        let written: Int = fwrite(base, 1, length, handle)
        if written != length {
            return 0 - 1
        }
        return written
    }

    /// Moves the position to `offset` measured from `from` and returns the new
    /// absolute position, or `-1` when the file is not open or is not
    /// seekable. One function rather than `seek` plus `tell`: the position
    /// after a successful seek is the position the caller asked about.
    pub fn seek(self, offset: Int, from: SeekFrom) -> Int {
        if !self.is_open() {
            return 0 - 1
        }
        let handle = record_handle(self.record)
        let moved: Int = _fseeki64(handle, offset, whence_of(from))
        if moved != 0 {
            return 0 - 1
        }
        let here: Int = _ftelli64(handle)
        if here < 0 {
            return 0 - 1
        }
        return here
    }

    /// Size in bytes, or `-1` when the file is not open or is not seekable.
    /// The position is restored, so `size` can be asked at any point without
    /// disturbing a read or write in progress.
    pub fn size(self) -> Int {
        if !self.is_open() {
            return 0 - 1
        }
        let handle = record_handle(self.record)
        let here: Int = _ftelli64(handle)
        if here < 0 {
            return 0 - 1
        }
        let to_end: Int = _fseeki64(handle, 0, 2)
        if to_end != 0 {
            return 0 - 1
        }
        let end: Int = _ftelli64(handle)
        let restored: Int = _fseeki64(handle, here, 0)
        if restored != 0 {
            return 0 - 1
        }
        if end < 0 {
            return 0 - 1
        }
        return end
    }

    /// Releases the handle. `0` on success, including when the handle is already
    /// released or was never open. `move self` makes a second `close` on the
    /// same binding a compile time error, and the shared record makes a second
    /// `close` through a copy a no-op.
    pub fn close(move self) -> Int {
        let empty: *mut U8 = none
        if self.record == empty {
            return 0
        }
        if !record_is_open(self.record) {
            return 0
        }
        let handle = record_claim(self.record)
        if handle == empty {
            return 0
        }
        let status: Int = fclose(handle)
        if status != 0 {
            return 0 - 1
        }
        return 0
    }
}

/// The one constructor. A failed open is a `File` whose `is_open()` is false.
pub fn open(path: String, mode: OpenMode) -> File {
    let empty: *mut U8 = none
    let no_units: *mut U16 = none
    let path_copy = w_string(path)
    if path_copy == no_units {
        return File { record: empty }
    }
    let mode_copy = w_string(mode_text(mode))
    if mode_copy == no_units {
        let released = release_wide(path_copy)
        return File { record: empty }
    }
    let handle: *mut U8 = _wfopen(path_copy, mode_copy)
    let released_path = release_wide(path_copy)
    let released_mode = release_wide(mode_copy)
    if handle == empty {
        return File { record: empty }
    }
    let record = record_new(handle)
    if record == empty {
        let closed = fclose(handle)
        return File { record: empty }
    }
    return File { record: record }
}

/// Releases `file` and returns the status. This is the transition shape that
/// `defer` needs: `defer close_file(file)` is legal today, and
/// `defer file.close()` is a compiler defect. It is a `File` method in
/// disguise and disappears with the destructor.
pub fn close_file(file: File) -> Int {
    return file.close()
}

/// Writes `contents` to `path`, replacing whatever was there. Returns the number
/// of bytes written, or `-1` when the file cannot be opened or the write is
/// short. `open` + `write` + `close`, spelled once.
pub fn write_file(path: String, contents: String) -> Int {
    let file: File = open(path, OpenMode.Write)
    if !file.is_open() {
        return 0 - 1
    }
    let written = file.write(contents)
    let closed = file.close()
    if written < 0 {
        return 0 - 1
    }
    if closed != 0 {
        return 0 - 1
    }
    return written
}

/// Reads the whole of `path` into a `String`, returning the contents and the
/// **byte count**: `-1` when the file cannot be opened, sized or read, and
/// otherwise the number of bytes read, which is `0` for an empty file. The
/// distinction matters: `0` is a successful empty read, `-1` is the only
/// failure. The buffer is allocated here and ownership passes to the returned
/// value; release it with `free_string` when it is no longer needed (the
/// empty-string result of a failure is not a heap block and needs no release).
pub fn read_file(path: String) -> (String, Int) {
    let file: File = open(path, OpenMode.Read)
    if !file.is_open() {
        return (take_string(none, 0), 0 - 1)
    }
    let size = file.size()
    if size < 0 {
        let closed = file.close()
        return (take_string(none, 0), 0 - 1)
    }
    let block: *mut U8 = malloc(size + 1)
    let empty: *mut U8 = none
    if block == empty {
        let closed = file.close()
        return (take_string(none, 0), 0 - 1)
    }
    let taken = file.read(block, size)
    let closed = file.close()
    if taken != size {
        let released = release(block)
        return (take_string(none, 0), 0 - 1)
    }
    let stop: *mut U8 = unsafe { block + size }
    unsafe {
        *stop = 0;
    }
    return (take_string(block, size), size)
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

/// Deletes `path`. `0` on success, `-1` when the file is absent or cannot be
/// removed.
pub fn remove_file(path: String) -> Int {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = _wremove(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Renames `from` to `to`. `0` on success, `-1` on failure.
pub fn rename_file(from: String, to: String) -> Int {
    let from_copy = w_string(from)
    let to_copy = w_string(to)
    let empty: *mut U16 = none
    if from_copy == empty {
        let released_to = release_wide(to_copy)
        return 0 - 1
    }
    if to_copy == empty {
        let released_from = release_wide(from_copy)
        return 0 - 1
    }
    let status: Int = _wrename(from_copy, to_copy)
    let released_from = release_wide(from_copy)
    let released_to = release_wide(to_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Creates the directory `path`. `0` on success, `-1` on failure. The parent
/// must already exist: this does not create intermediate directories.
pub fn create_dir(path: String) -> Int {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = _wmkdir(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Removes the empty directory `path`. `0` on success, `-1` on failure.
pub fn remove_dir(path: String) -> Int {
    let path_copy = w_string(path)
    let empty: *mut U16 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = _wrmdir(path_copy)
    let released = release_wide(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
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
        let source_slot: *const U8 = unsafe { parent_base + index }
        let byte: U8 = unsafe { *source_slot }
        let target_slot: *mut U8 = unsafe { raw + index }
        unsafe {
            *target_slot = byte;
        }
        index = index + 1
    }
    if separator == 1 {
        let separator_slot: *mut U8 = unsafe { raw + parent_length }
        unsafe {
            *separator_slot = 47;
        }
    }
    var step = 0
    while step < child_width {
        let source_slot: *const U8 = unsafe { child_base + (child_start + step) }
        let byte: U8 = unsafe { *source_slot }
        let target_slot: *mut U8 = unsafe { raw + (parent_length + separator + step) }
        unsafe {
            *target_slot = byte;
        }
        step = step + 1
    }
    let stop: *mut U8 = unsafe { raw + total }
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
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let length_address: *const Int = unsafe { length_slot + 1 }
    return unsafe { *length_address }
}

fn text_base(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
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
    let stop: *mut U16 = unsafe { raw + written }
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
    let cursor: *const U8 = unsafe { base + index }
    let loaded: U8 = unsafe { *cursor }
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
    let field: *mut *mut U8 = unsafe { (&out) as *mut *mut U8 }
    unsafe {
        *field = block;
    }
    let length_slot: *mut *mut U8 = unsafe { field + 1 }
    let length_address: *mut Int = unsafe { length_slot as *mut Int }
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
    let handle_slot: *mut *mut U8 = unsafe { record as *mut *mut U8 }
    unsafe {
        *handle_slot = handle;
    }
    set_open_field(record, 1)
    return record
}

fn record_handle(record: *mut U8) -> *mut U8 {
    let handle_slot: *const *mut U8 = unsafe { record as *const *mut U8 }
    return unsafe { *handle_slot }
}

fn record_is_open(record: *mut U8) -> Bool {
    let open_slot: *const Int = unsafe { (record as *const Int) + 1 }
    let flag: Int = unsafe { *open_slot }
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

fn set_open_field(record: *mut U8, flag: Int) -> Int {
    let open_slot: *mut Int = unsafe { (record as *mut Int) + 1 }
    unsafe {
        *open_slot = flag;
    }
    return 0
}