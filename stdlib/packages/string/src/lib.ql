package std.string

// Byte oriented string operations over the built-in `String` (`{ ptr, i64 }`).
//
// `String` is a fat pointer: a data pointer followed by the byte length. Both
// fields are read through the value's own address, because `&x` is only
// available on local bindings and parameters.
//
// Ownership: a `String` carries no destructor and a foreign block cannot be
// moved, so every function here that allocates hands ownership to its caller.
// Release the result with `std.io.free_string`, the one release in the
// standard library. Two rules follow, and neither is checked by the compiler:
//
// - Only a result of this package (or `std.strconv`, `std.io.join_path`,
//   `std.io.read_file`) is a heap block. Calling `free_string` on a literal
//   frees the module's read only data, which is undefined behaviour.
// - Freeing the same value twice is undefined behaviour too, so after
//   `free_string(text)` no binding may still be used.
//
// Allocation failure and an over-large size are reported the only way a return
// value that is itself a `String` can report them: the result is the empty
// string (length `0`, null block) rather than a crash. A caller that needs
// to tell "empty" from "failed" must size the work itself.
//
// `memcmp` is deliberately not used: its C return type is `int` (32 bits) and
// declaring it `-> Int` here would read a negative result as `4294967295`.
// Byte loops keep every comparison in the language's own `Int`.

use std.option.Option as Option
use std.result.Result as Result

/// The only thing that can fail in this package: a caller supplied buffer that
/// cannot hold the pieces a split produces. Named after its domain per
/// `docs/design/stdlib-api.md` 2.2, and the only error enum this package
/// exports.
pub enum CapacityError {
    TooSmall,
}

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8
}

fn address_of(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
}

fn byte_at_or(text: String, index: Int) -> Int {
    let base = address_of(text)
    let cursor: *const U8 = unsafe {
        base + index
    }
    let loaded: U8 = unsafe {
        *cursor
    }
    return loaded as Int
}

/// Allocates `bytes` bytes and never a zero sized block, so that a zero length
/// result still carries a non-null data pointer. A negative size (which an
/// overflowed multiplication produces) and a failed `malloc` both report the
/// null block: the caller must check before writing through it.
fn reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    if bytes < 0 {
        let empty: *mut U8 = none
        return empty
    }
    return malloc(1)
}

/// The only way out of a failed allocation: an empty `String` with a null
/// block, which every reader here handles because the length is `0`.
fn no_string() -> String {
    let empty: *mut U8 = none
    return build(empty, 0)
}

fn build(block: *mut U8, bytes: Int) -> String {
    var out: String = "x"
    let out_slot: *mut *const U8 = unsafe {
        (&out) as *mut *const U8
    }
    unsafe {
        *out_slot = block;
    }
    let out_len: *mut Int = unsafe {
        out_slot as *mut Int + 1
    }
    unsafe {
        *out_len = bytes;
    }
    return out
}

/// The byte length both `len` and `is_empty` report: the ABI stores bytes
/// and this package never decodes UTF-8.
fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    let length_slot: *const Int = unsafe {
        view as *const Int
    }
    let second: *const Int = unsafe {
        length_slot + 1
    }
    return unsafe {
        *second
    }
}

/// `byte_at`'s index check with `-1` for a miss. The `-1` stays under the
/// public surface: `String.byte_at` turns it into `Option` (rule 5), and `-1`
/// is the shape that keeps this helper's callers in `Int` arithmetic.
fn byte_at_index(text: String, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= width_of(text) {
        return 0 - 1
    }
    return byte_at_or(text, index)
}

/// order is the lexicographic three way comparison, folded to `-1` / `0` /
/// `1` so callers only depend on the sign.
fn order_text(left: String, right: String) -> Int {
    let left_width = width_of(left)
    let right_width = width_of(right)
    let shared = if left_width < right_width {
        left_width
    } else {
        right_width
    }
    var index = 0
    while index < shared {
        let left_byte = byte_at_or(left, index)
        let right_byte = byte_at_or(right, index)
        if left_byte < right_byte {
            return 0 - 1
        }
        if left_byte > right_byte {
            return 1
        }
        index = index + 1
    }
    if left_width < right_width {
        return 0 - 1
    }
    if left_width > right_width {
        return 1
    }
    return 0
}

fn starts_with_text(text: String, prefix: String) -> Bool {
    let prefix_width = width_of(prefix)
    if prefix_width > width_of(text) {
        return false
    }
    var index = 0
    while index < prefix_width {
        if byte_at_or(text, index) != byte_at_or(prefix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

fn ends_with_text(text: String, suffix: String) -> Bool {
    let suffix_width = width_of(suffix)
    let text_width = width_of(text)
    if suffix_width > text_width {
        return false
    }
    let offset = text_width - suffix_width
    var index = 0
    while index < suffix_width {
        if byte_at_or(text, offset + index) != byte_at_or(suffix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

/// The first byte offset where `needle` matches, or `-1` for a miss (private;
/// `String.index_of` turns it into `Option`). An empty needle matches at `0`,
/// following the empty substring convention.
fn index_of_text(text: String, needle: String) -> Int {
    let needle_width = width_of(needle)
    let text_width = width_of(text)
    if needle_width > text_width {
        return 0 - 1
    }
    var start = 0
    while start + needle_width <= text_width {
        var offset = 0
        var matched = true
        while offset < needle_width {
            if byte_at_or(text, start + offset) != byte_at_or(needle, offset) {
                matched = false
                offset = needle_width
            } else {
                offset = offset + 1
            }
        }
        if matched {
            return start
        }
        start = start + 1
    }
    return 0 - 1
}

fn contains_text(text: String, needle: String) -> Bool {
    return index_of_text(text, needle) >= 0
}

/// `concat` copies both inputs into one fresh block; the inputs stay valid.
fn concat_text(left: String, right: String) -> String {
    let left_width = width_of(left)
    let right_width = width_of(right)
    let total = left_width + right_width
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    if left_width > 0 {
        memcpy(block, address_of(left), left_width)
    }
    if right_width > 0 {
        let tail_source = address_of(right)
        let tail_target: *mut U8 = unsafe {
            block + left_width
        }
        let tail = memcpy(tail_target, tail_source, right_width)
    }
    return build(block, total)
}

/// `slice` copies `[start, end)` out of `text` into a fresh block, clamping
/// both ends into range; a reversed or empty range yields the empty string.
fn slice_text(text: String, start: Int, end: Int) -> String {
    let text_width = width_of(text)
    var low = start
    if low < 0 {
        low = 0
    }
    var high = end
    if high > text_width {
        high = text_width
    }
    if high < low {
        high = low
    }
    let total = high - low
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    if total > 0 {
        let source: *const U8 = unsafe {
            address_of(text) + low
        }
        memcpy(block, source, total)
    }
    return build(block, total)
}

/// `matches_at` reports whether `needle` (with pre-computed `needle_width`)
/// starts at `start`; an empty needle matches at every in-range start.
fn matches_at(text: String, start: Int, needle: String, needle_width: Int) -> Bool {
    var offset = 0
    while offset < needle_width {
        if byte_at_or(text, start + offset) != byte_at_or(needle, offset) {
            return false
        }
        offset = offset + 1
    }
    return true
}

/// `put_byte` writes one byte into a fresh block; the value is masked by the
/// `U8` store, so callers pass the `0..=255` byte they want.
fn put_byte(block: *mut U8, index: Int, value: Int) {
    let slot: *mut U8 = unsafe {
        block + index
    }
    unsafe {
        *slot = value as U8;
    }
}

/// `copy_range` copies `bytes` bytes from `source[source_offset..]` to
/// `target[target_offset..]`; a zero length copy touches nothing.
fn copy_range(target: *mut U8, target_offset: Int, source: String, source_offset: Int, bytes: Int) -> Int {
    if bytes > 0 {
        let destination: *mut U8 = unsafe {
            target + target_offset
        }
        let origin: *const U8 = unsafe {
            address_of(source) + source_offset
        }
        memcpy(destination, origin, bytes)
    }
    return 0
}

fn is_space_byte(value: Int) -> Bool {
    if value == 32 {
        return true
    }
    if value == 9 {
        return true
    }
    if value == 10 {
        return true
    }
    if value == 13 {
        return true
    }
    return false
}

/// The last byte offset where `needle` matches, or `-1` for a miss (private;
/// `String.last_index_of` turns it into `Option`). An empty needle reports the
/// byte length, the last position the empty substring matches at, mirroring
/// `index_of`'s opening match at `0`.
fn last_index_of_text(text: String, needle: String) -> Int {
    let needle_width = width_of(needle)
    let text_width = width_of(text)
    if needle_width > text_width {
        return 0 - 1
    }
    var start = text_width - needle_width
    while start >= 0 {
        if matches_at(text, start, needle, needle_width) {
            return start
        }
        start = start - 1
    }
    return 0 - 1
}

/// `repeat` concatenates `count` copies of `text` into one fresh block; a
/// non-positive count yields the empty string.
fn repeat_text(text: String, count: Int) -> String {
    let width = width_of(text)
    if count <= 0 {
        return build(reserve(0), 0)
    }
    if width == 0 {
        return build(reserve(0), 0)
    }
    // `width * count` wraps, and a wrapped size is a heap overwrite: check the
    // product against a division before anything trusts it.
    let total = width * count
    if total / count != width {
        return no_string()
    }
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    var index = 0
    while index < count {
        copy_range(block, index * width, text, 0, width)
        index = index + 1
    }
    return build(block, total)
}

/// `trim` drops the ASCII whitespace (space, tab, newline, carriage return)
/// around `text` and returns the remaining bytes as a fresh block; a text that
/// is all whitespace yields the empty string.
fn trim_text(text: String) -> String {
    let width = width_of(text)
    var low = 0
    while low < width && is_space_byte(byte_at_or(text, low)) {
        low = low + 1
    }
    var high = width
    while high > low && is_space_byte(byte_at_or(text, high - 1)) {
        high = high - 1
    }
    return slice_text(text, low, high)
}

/// `to_upper` maps `a..z` to `A..Z` and leaves every other byte alone: the
/// transform is ASCII only and never changes the byte length.
fn to_upper_text(text: String) -> String {
    let width = width_of(text)
    let block = reserve(width)
    if block == none {
        return no_string()
    }
    var index = 0
    while index < width {
        var value = byte_at_or(text, index)
        if value >= 97 && value <= 122 {
            value = value - 32
        }
        put_byte(block, index, value)
        index = index + 1
    }
    return build(block, width)
}

/// `to_lower` maps `A..Z` to `a..z` and leaves every other byte alone: the
/// transform is ASCII only and never changes the byte length.
fn to_lower_text(text: String) -> String {
    let width = width_of(text)
    let block = reserve(width)
    if block == none {
        return no_string()
    }
    var index = 0
    while index < width {
        var value = byte_at_or(text, index)
        if value >= 65 && value <= 90 {
            value = value + 32
        }
        put_byte(block, index, value)
        index = index + 1
    }
    return build(block, width)
}

/// Builds the `String` that owns `block`: `bytes` bytes starting at
/// `block`, no copy and no terminator. The caller gives up the block --
/// the result is the block's only owner, so releasing the result (with
/// `std.io.free_string`, for instance) releases `block`. A null `block`
/// with `bytes` `0` is the empty string, the shape `no_string` builds.
///
/// A free function rather than an `extend String` method: it has no
/// receiver, and a receiver-less member of an `extend` block gets no
/// cross-package bridge declaration (measured 2026-12-04).
pub fn adopt(block: *mut U8, bytes: Int) -> String {
    return build(block, bytes)
}

/// `join` copies the `count` strings reached through `values` into one fresh
/// block with `separator` between neighbours, reporting the block through the
/// return value; `count` of `0` yields the empty string and one value is
/// copied without a separator.
///
/// The array is passed as a pointer plus a runtime count because a generic
/// `join[N]([String; N])` cannot be exported: the toolchain refuses a bridge
/// for a public generic function whose parameter is a fixed-length array.
/// Each slot holds one `String` (`{ ptr, i64 }`) and the strings
/// themselves stay valid.
pub fn join(values: *const String, count: Int, separator: String) -> String {
    return join_window(values, 0, count, separator)
}

fn join_window(values: *const String, offset: Int, count: Int, separator: String) -> String {
    if count <= 0 {
        return build(reserve(0), 0)
    }
    let separator_width = width_of(separator)
    var total = 0
    var index = 0
    while index < count {
        if index > 0 {
            total = total + separator_width
        }
        let slot: *const String = unsafe {
            values + offset + index
        }
        let value: String = unsafe {
            *slot
        }
        total = total + width_of(value)
        index = index + 1
    }
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    var position = 0
    index = 0
    while index < count {
        if index > 0 {
            copy_range(block, position, separator, 0, separator_width)
            position = position + separator_width
        }
        let slot: *const String = unsafe {
            values + offset + index
        }
        let value: String = unsafe {
            *slot
        }
        let width = width_of(value)
        copy_range(block, position, value, 0, width)
        position = position + width
        index = index + 1
    }
    return build(block, total)
}

/// `count_matches` reports the number of non-overlapping occurrences, scanning
/// left to right; an empty needle matches between every byte, so the count is
/// `width_of(text) + 1`.
fn count_matches(text: String, needle: String) -> Int {
    let needle_width = width_of(needle)
    let text_width = width_of(text)
    if needle_width == 0 {
        return text_width + 1
    }
    var matches = 0
    var start = 0
    while start + needle_width <= text_width {
        if matches_at(text, start, needle, needle_width) {
            matches = matches + 1
            start = start + needle_width
        } else {
            start = start + 1
        }
    }
    return matches
}

/// `replace` rewrites every non-overlapping occurrence of `needle` with
/// `replacement` into one fresh block, scanning left to right; the inputs stay
/// valid. An empty needle inserts `replacement` between every byte and at both
/// ends, the same empty-substring convention `index_of` uses.
fn replace_text(text: String, needle: String, replacement: String) -> String {
    let needle_width = width_of(needle)
    let replacement_width = width_of(replacement)
    let text_width = width_of(text)
    let matches = count_matches(text, needle)
    if matches == 0 {
        return slice_text(text, 0, text_width)
    }
    let grown = matches * replacement_width
    if matches > 0 && grown / matches != replacement_width {
        return no_string()
    }
    let total = text_width + grown - matches * needle_width
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    var cursor = 0
    var position = 0
    while cursor < text_width {
        var hit = false
        if needle_width == 0 {
            hit = true
        } else if cursor + needle_width <= text_width {
            hit = matches_at(text, cursor, needle, needle_width)
        }
        if hit {
            copy_range(block, position, replacement, 0, replacement_width)
            position = position + replacement_width
            if needle_width == 0 {
                let kept = byte_at_or(text, cursor)
                put_byte(block, position, kept)
                position = position + 1
                cursor = cursor + 1
            } else {
                cursor = cursor + needle_width
            }
        } else {
            let kept = byte_at_or(text, cursor)
            put_byte(block, position, kept)
            position = position + 1
            cursor = cursor + 1
        }
    }
    if needle_width == 0 {
        copy_range(block, position, replacement, 0, replacement_width)
        position = position + replacement_width
    }
    return build(block, total)
}

/// `split_count` reports how many pieces `split_into` would produce: one more
/// than the non-overlapping occurrence count, so a separator that never appears
/// yields `1`. An empty separator cuts between every byte, yielding
/// `width_of(text) + 1` pieces, the same convention `replace` uses for an empty
/// needle.
fn split_count_text(text: String, separator: String) -> Int {
    if width_of(separator) == 0 {
        return width_of(text) + 1
    }
    return count_matches(text, separator) + 1
}

/// `split_into` writes the pieces of `text` split on `separator` into the
/// caller's buffer of `String` slots, each piece a freshly allocated block, and
/// reports how many slots it used. It reports `-1` without writing anything
/// when `capacity` is smaller than `split_count`. This out-parameter shape
/// stands in for a `[String; N]` return, which cannot have a dynamic length.
fn split_into_buffer(text: String, separator: String, buffer: *mut String, capacity: Int) -> Int {
    let pieces = split_count_text(text, separator)
    let separator_width = width_of(separator)
    let text_width = width_of(text)
    if separator_width == 0 {
        var index = 0
        while index < text_width {
            let piece = slice_text(text, index, index + 1)
            let slot: *mut String = unsafe {
                buffer + index
            }
            unsafe {
                *slot = piece
            }
            index = index + 1
        }
        let trailing = slice_text(text, text_width, text_width)
        let trailing_slot: *mut String = unsafe {
            buffer + text_width
        }
        unsafe {
            *trailing_slot = trailing
        }
        return pieces
    }
    var written = 0
    var start = 0
    var cursor = 0
    while cursor < text_width {
        var hit = false
        if cursor + separator_width <= text_width {
            hit = matches_at(text, cursor, separator, separator_width)
        }
        if hit {
            let piece = slice_text(text, start, cursor)
            let slot: *mut String = unsafe {
                buffer + written
            }
            unsafe {
                *slot = piece
            }
            written = written + 1
            cursor = cursor + separator_width
            start = cursor
        } else {
            cursor = cursor + 1
        }
    }
    let tail = slice_text(text, start, text_width)
    let tail_slot: *mut String = unsafe {
        buffer + written
    }
    unsafe {
        *tail_slot = tail
    }
    written = written + 1
    return written
}

// --- the public surface: methods on `String` ------------------------------
//
// Rule 1 of `docs/design/stdlib-api.md`: the first parameter *is* the value
// being operated on, so these are methods, and a caller writes `text.len()`
// rather than `std.string.len(text)`. The byte-level functions above stay in
// this file as private helpers: they take the receiver by value, which is the
// one form an `extend` body can always pass (`&self` is rejected, see the
// package comment).
//
// Rule 5: a read that can miss returns `Option`, and an action that can fail
// returns `Result` -- there is no `-1` and there is no status `Int` on this
// surface, so a caller who forgets to check gets a type error rather than a
// byte offset of `-1`.
//
// Rule 6: `equal` is gone -- `"a" == "b"` compares the bytes of two
// `String`s in this language (`examples/record-report/tests/smoke.ql` compares
// with `==` at its `expect_text`), so wrapping it would be wrapping the
// language.
//
// Rule 7/8: `String` stays copyable and is never dropped
// (`docs/design/destructors.md` 5), so no method here owns or releases its
// receiver: a method returns a fresh block and the caller still releases it with
// `std.io.free_string`.
extend String {
    /// The data pointer half of the record, `{ ptr, i64 }`'s first field,
    /// for a caller that hands the bytes to a C function or releases the block.
    /// `len` answers the other half. Read through the receiver's own address,
    /// the same way every private helper in this file does, because `&self` is
    /// not available in an `extend` body.
    pub fn cell(self) -> *const U8 {
        return address_of(self)
    }

    /// Writes `byte` at `index` in place, through the receiver's data pointer,
    /// and reports whether `index` was in range. The length is not changed and
    /// no block is allocated: this is the in-place primitive behind the string
    /// builders in `std.out`, `std.in` and `std.strconv`.
    ///
    /// The receiver's block must be writable and not shared with a literal:
    /// writing through a literal's data pointer corrupts the module's read only
    /// data. Same unchecked precondition as `free_string`'s "only a heap block".
    pub fn set_byte(var self, index: Int, byte: Int) -> Bool {
        if index < 0 {
            return false
        }
        if index >= width_of(self) {
            return false
        }
        let block: *mut U8 = unsafe {
            address_of(self) as *mut U8
        }
        put_byte(block, index, byte)
        return true
    }

    /// Byte length, not the character count: the ABI stores bytes and this
    /// package never decodes UTF-8.
    pub fn len(self) -> Int {
        return width_of(self)
    }

    pub fn is_empty(self) -> Bool {
        return width_of(self) == 0
    }

    /// The byte at `index`, or `Option.None` when `index` is out of range --
    /// `-1` used to stand for the miss and could collide with no byte value,
    /// but it also read as "program failed" in a process exit code.
    pub fn byte_at(self, index: Int) -> Option[Int] {
        let byte: Int = byte_at_index(self, index)
        if byte < 0 {
            return Option.None
        }
        return Option.Some(byte)
    }

    /// The lexicographic three way comparison, `-1` / `0` / `1`. The three
    /// values are the comparison's own result, not a miss: `starts_with`,
    /// `ends_with` and the sort call sites depend on the sign only.
    pub fn order(self, other: String) -> Int {
        return order_text(self, other)
    }

    pub fn starts_with(self, prefix: String) -> Bool {
        return starts_with_text(self, prefix)
    }

    pub fn ends_with(self, suffix: String) -> Bool {
        return ends_with_text(self, suffix)
    }

    /// The first byte offset where `needle` matches, or `Option.None`. An
    /// empty needle matches at `0`, the empty substring convention.
    pub fn index_of(self, needle: String) -> Option[Int] {
        let offset: Int = index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    /// The last byte offset where `needle` matches, or `Option.None`. An empty
    /// needle reports the byte length, the last position it matches at.
    pub fn last_index_of(self, needle: String) -> Option[Int] {
        let offset: Int = last_index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn contains(self, needle: String) -> Bool {
        return contains_text(self, needle)
    }

    /// Both inputs stay valid; the result is a fresh block the caller owns.
    pub fn concat(self, other: String) -> String {
        return concat_text(self, other)
    }

    /// Copies `[start, end)` into a fresh block, clamping both ends into range;
    /// a reversed or empty range yields the empty string.
    pub fn slice(self, start: Int, end: Int) -> String {
        return slice_text(self, start, end)
    }

    /// `count` copies of the receiver into one fresh block; a non-positive
    /// count yields the empty string.
    pub fn repeat(self, count: Int) -> String {
        return repeat_text(self, count)
    }

    /// Drops the ASCII whitespace (space, tab, newline, carriage return) around
    /// the receiver and returns the rest as a fresh block.
    pub fn trim(self) -> String {
        return trim_text(self)
    }

    /// ASCII only: maps `a..z` to `A..Z` and leaves every other byte alone.
    pub fn to_upper(self) -> String {
        return to_upper_text(self)
    }

    /// ASCII only: maps `A..Z` to `a..z` and leaves every other byte alone.
    pub fn to_lower(self) -> String {
        return to_lower_text(self)
    }

    /// Every non-overlapping occurrence of `needle` rewritten into one fresh
    /// block; an empty needle inserts `replacement` between every byte and at
    /// both ends.
    pub fn replace(self, needle: String, replacement: String) -> String {
        return replace_text(self, needle, replacement)
    }

    /// How many pieces a split would produce: one more than the non-overlapping
    /// occurrence count, and `len + 1` for an empty separator.
    pub fn split_count(self, separator: String) -> Int {
        return split_count_text(self, separator)
    }

    /// Writes the pieces into the caller's `String` slots, each a freshly
    /// allocated block, and reports how many slots it used. `capacity` smaller
    /// than `split_count` is the one failure this package can report, so it is
    /// a `Result` (rule 5) rather than the old `-1`.
    ///
    /// The buffer is the caller's: the out-parameter shape stands in for a
    /// `[String; N]` return, which cannot have a dynamic length today.
    pub fn split_into(self, separator: String, buffer: *mut String, capacity: Int) -> Result[Int, CapacityError] {
        let pieces: Int = split_count_text(self, separator)
        if capacity < pieces {
            return Result.Err(CapacityError.TooSmall)
        }
        let written: Int = split_into_buffer(self, separator, buffer, capacity)
        return Result.Ok(written)
    }
}
