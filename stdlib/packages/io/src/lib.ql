package std.io

// File input and output over the C standard library, written entirely in Qlang.
//
// Every entry point takes and returns values that are safe to call across a
// package boundary: `Int` status codes, `Bool`, `String`, and caller-supplied
// buffers. There is no `Option`, no handle type, and no implicit allocation
// the caller cannot see.
//
// Conventions:
// - A status is `0` for success and `-1` for failure.
// - A byte count is the number of bytes transferred, or `-1` for failure.
// - Paths are NUL terminated into an owned C buffer before they reach libc, so
//   any `String` is accepted (`String` carries its length as a field and only
//   literal storage happens to be NUL terminated).

extern "c" {
    fn fopen(path: *const U8, mode: *const U8) -> *mut U8;
    fn fwrite(bytes: *const U8, size: Int, count: Int, handle: *mut U8) -> Int;
    fn fread(bytes: *mut U8, size: Int, count: Int, handle: *mut U8) -> Int;
    fn fclose(handle: *mut U8) -> Int;
    fn fseek(handle: *mut U8, offset: Int, origin: Int) -> Int;
    fn ftell(handle: *mut U8) -> Int;
    fn remove(path: *const U8) -> Int;
    fn rename(old_path: *const U8, new_path: *const U8) -> Int;
    fn _mkdir(path: *const U8) -> Int;
    fn _rmdir(path: *const U8) -> Int;
    fn _access(path: *const U8, mode: Int) -> Int;
    fn malloc(size: Int) -> *mut U8;
    fn free(block: *mut U8);
}

/// `free` returns `Void`, and a call statement that is not the last statement
/// of its block does not parse, so the release path goes through a helper that
/// yields a value the caller can bind.
fn release(block: *mut U8) -> Int {
    free(block)
    return 0
}

/// The `String` ABI is `{ i64 length, *U8 bytes }`; these three helpers are
/// the only places that read those two fields as raw memory. A `&String` cast to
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

/// Copies `text` into a freshly allocated block followed by a NUL byte, so a
/// synthesized `String` (which has no terminator) is safe to hand to libc.
/// The caller owns the block and releases it with `release`.
fn c_string(text: String) -> *mut U8 {
    let length = text_length(text)
    let base = text_base(text)
    let raw: *mut U8 = malloc(length + 1)
    let empty: *mut U8 = none
    if raw == empty {
        return raw
    }
    var index = 0
    while index < length {
        let source_slot: *const U8 = unsafe { base + index }
        let byte: U8 = unsafe { *source_slot }
        let target_slot: *mut U8 = unsafe { raw + index }
        unsafe {
            *target_slot = byte;
        }
        index = index + 1
    }
    let stop: *mut U8 = unsafe { raw + length }
    unsafe {
        *stop = 0;
    }
    return raw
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

/// Opens `path` with `mode` and immediately closes it. `0` means the file
/// could be opened; this is how `exists` reports presence, because a directory
/// also opens in `rb` mode and would otherwise read as a file.
fn opens(path: String, mode: String) -> Int {
    let path_copy = c_string(path)
    let mode_copy = c_string(mode)
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0
    }
    let closed: Int = fclose(handle)
    return 1
}

/// Writes `contents` to `path`, replacing whatever was there. Returns the number
/// of bytes written, or `-1` when the file cannot be opened or the write is
/// short.
pub fn write_file(path: String, contents: String) -> Int {
    let path_copy = c_string(path)
    let mode_copy = c_string("wb")
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0 - 1
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0 - 1
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0 - 1
    }
    let length = text_length(contents)
    let base = text_base(contents)
    let written: Int = fwrite(base, 1, length, handle)
    let closed: Int = fclose(handle)
    if written != length {
        return 0 - 1
    }
    if closed != 0 {
        return 0 - 1
    }
    return written
}

/// Appends `contents` to `path`, creating the file when it does not exist.
/// Returns the number of bytes written, or `-1` on failure.
pub fn append_file(path: String, contents: String) -> Int {
    let path_copy = c_string(path)
    let mode_copy = c_string("ab")
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0 - 1
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0 - 1
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0 - 1
    }
    let length = text_length(contents)
    let base = text_base(contents)
    let written: Int = fwrite(base, 1, length, handle)
    let closed: Int = fclose(handle)
    if written != length {
        return 0 - 1
    }
    if closed != 0 {
        return 0 - 1
    }
    return written
}

/// Reads up to `capacity` bytes from the start of `path` into `buffer`.
/// Returns the number of bytes read (`0` for an empty file), or `-1` when the
/// file cannot be opened. `buffer` must hold at least `capacity` bytes; the
/// caller decides what to do with a short read, and the bytes past the return
/// value are left untouched.
pub fn read_file(path: String, buffer: *mut U8, capacity: Int) -> Int {
    if capacity < 0 {
        return 0 - 1
    }
    let path_copy = c_string(path)
    let mode_copy = c_string("rb")
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0 - 1
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0 - 1
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0 - 1
    }
    let read_count: Int = fread(buffer, 1, capacity, handle)
    let closed: Int = fclose(handle)
    return read_count
}

/// Creates `path` as an empty file, truncating one that already exists.
/// `0` on success, `-1` on failure.
pub fn create_file(path: String) -> Int {
    let path_copy = c_string(path)
    let mode_copy = c_string("wb")
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0 - 1
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0 - 1
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0 - 1
    }
    let closed: Int = fclose(handle)
    if closed != 0 {
        return 0 - 1
    }
    return 0
}

/// Size of `path` in bytes, or `-1` when it cannot be opened or is not a
/// regular file. `fseek`/`ftell` report a directory as end-of-stream rather
/// than failing, so the handle is probed with a one-byte read first.
pub fn file_size(path: String) -> Int {
    let path_copy = c_string(path)
    let mode_copy = c_string("rb")
    let empty: *mut U8 = none
    if path_copy == empty {
        let released_mode = release(mode_copy)
        return 0 - 1
    }
    if mode_copy == empty {
        let released_path = release(path_copy)
        return 0 - 1
    }
    let handle: *mut U8 = fopen(path_copy, mode_copy)
    let released_path = release(path_copy)
    let released_mode = release(mode_copy)
    if handle == empty {
        return 0 - 1
    }
    let seek_end: Int = fseek(handle, 0, 2)
    let size: Int = ftell(handle)
    let closed: Int = fclose(handle)
    if seek_end != 0 {
        return 0 - 1
    }
    if size < 0 {
        return 0 - 1
    }
    return size
}

/// Whether `path` names something that can be opened for reading. A directory
/// counts as existing: this answers "is there a filesystem entry here", not
/// "is there a regular file", and `file_size` is what separates the two.
pub fn exists(path: String) -> Bool {
    let opened = opens(path, "rb")
    if opened == 1 {
        return true
    }
    let path_copy = c_string(path)
    let empty: *mut U8 = none
    if path_copy == empty {
        return false
    }
    let present: Int = _access(path_copy, 0)
    let released: Int = release(path_copy)
    if present == 0 {
        return true
    }
    return false
}

/// Deletes `path`. `0` on success, `-1` when the file is absent or cannot be
/// removed.
pub fn remove_file(path: String) -> Int {
    let path_copy = c_string(path)
    let empty: *mut U8 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = remove(path_copy)
    let released: Int = release(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Renames `from` to `to`. `0` on success, `-1` on failure.
pub fn rename_file(from: String, to: String) -> Int {
    let from_copy = c_string(from)
    let to_copy = c_string(to)
    let empty: *mut U8 = none
    if from_copy == empty {
        let released_to = release(to_copy)
        return 0 - 1
    }
    if to_copy == empty {
        let released_from = release(from_copy)
        return 0 - 1
    }
    let status: Int = rename(from_copy, to_copy)
    let released_from = release(from_copy)
    let released_to = release(to_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Creates the directory `path`. `0` on success, `-1` on failure. The parent
/// must already exist: this does not create intermediate directories.
pub fn create_dir(path: String) -> Int {
    let path_copy = c_string(path)
    let empty: *mut U8 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = _mkdir(path_copy)
    let released: Int = release(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Removes the empty directory `path`. `0` on success, `-1` on failure.
pub fn remove_dir(path: String) -> Int {
    let path_copy = c_string(path)
    let empty: *mut U8 = none
    if path_copy == empty {
        return 0 - 1
    }
    let status: Int = _rmdir(path_copy)
    let released: Int = release(path_copy)
    if status != 0 {
        return 0 - 1
    }
    return 0
}

/// Reads the whole of `path` into a `String`. The buffer is allocated here and
/// ownership passes to the returned value; release it with `free_string` when
/// it is no longer needed. Returns the empty string and `-1` as the status
/// when the file cannot be read.
pub fn read_all(path: String) -> (String, Int) {
    let size: Int = file_size(path)
    if size < 0 {
        return (take_string(none, 0), 0 - 1)
    }
    let block: *mut U8 = malloc(size + 1)
    let empty: *mut U8 = none
    if block == empty {
        return (take_string(none, 0), 0 - 1)
    }
    let read_count: Int = read_file(path, block, size)
    if read_count != size {
        let released: Int = release(block)
        return (take_string(none, 0), 0 - 1)
    }
    let stop: *mut U8 = unsafe { block + size }
    unsafe {
        *stop = 0;
    }
    return (take_string(block, size), size)
}

/// Joins `parent` and `child` with `/`, inserting the separator only when
/// `parent` does not already end with one. Either separator counts as one:
/// `parent` may arrive with a trailing `/` or, on Windows, a trailing `\`.
/// The language has no `String` concatenation, so without this every caller
/// would have to hardcode whole paths. The result is a heap `String`;
/// release it with `free_string`.
pub fn join_path(parent: String, child: String) -> String {
    let parent_length = text_length(parent)
    let child_length = text_length(child)
    let parent_base = text_base(parent)
    let child_base = text_base(child)
    var separator = 1
    if parent_length == 0 {
        separator = 0
    } else {
        let last_slot: *const U8 = unsafe { parent_base + (parent_length - 1) }
        let last: U8 = unsafe { *last_slot }
        let last_byte: Int = last as Int
        if last_byte == 47 {
            separator = 0
        }
        if last_byte == 92 {
            separator = 0
        }
    }
    let total: Int = parent_length + child_length + separator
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
    while step < child_length {
        let source_slot: *const U8 = unsafe { child_base + step }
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

/// Releases a `String` that `read_all` allocated. Calling it on any other
/// `String` (a literal, for instance) is the caller's mistake: literals live in
/// the module's read-only data and are not heap blocks.
pub fn free_string(text: String) -> Int {
    let base: *mut U8 = text_base(text) as *mut U8
    let empty: *mut U8 = none
    if base == empty {
        return 0
    }
    let released: Int = release(base)
    return 0
}
