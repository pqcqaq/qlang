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

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8;
}

fn address_of(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn byte_at_or(text: String, index: Int) -> Int {
    let base = address_of(text)
    let cursor: *const U8 = unsafe { base + index }
    let loaded: U8 = unsafe { *cursor }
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
    let out_slot: *mut *const U8 = unsafe { (&out) as *mut *const U8 }
    unsafe { *out_slot = block; }
    let out_len: *mut Int = unsafe { (out_slot as *mut Int) + 1 }
    unsafe { *out_len = bytes; }
    return out
}

/// `len` reports the byte length, not the character count: the ABI stores
/// bytes and this package never decodes UTF-8.
pub fn len(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

pub fn is_empty(text: String) -> Bool {
    return len(text) == 0
}

/// `byte_at` reports an out of range index as `-1`, which no byte value can
/// collide with because bytes are `0..=255`.
pub fn byte_at(text: String, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= len(text) {
        return 0 - 1
    }
    return byte_at_or(text, index)
}

pub fn equal(left: String, right: String) -> Bool {
    let width = len(left)
    if width != len(right) {
        return false
    }
    var index = 0
    while index < width {
        if byte_at_or(left, index) != byte_at_or(right, index) {
            return false
        }
        index = index + 1
    }
    return true
}

/// order is the lexicographic three way comparison, folded to `-1` / `0` /
/// `1` so callers only depend on the sign.
pub fn order(left: String, right: String) -> Int {
    let left_width = len(left)
    let right_width = len(right)
    let shared = if left_width < right_width { left_width } else { right_width }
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

pub fn starts_with(text: String, prefix: String) -> Bool {
    let prefix_width = len(prefix)
    if prefix_width > len(text) {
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

pub fn ends_with(text: String, suffix: String) -> Bool {
    let suffix_width = len(suffix)
    let text_width = len(text)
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

/// `index_of` reports the first byte offset where `needle` matches, or `-1`.
/// An empty needle matches at `0`, following the empty substring convention.
pub fn index_of(text: String, needle: String) -> Int {
    let needle_width = len(needle)
    let text_width = len(text)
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

pub fn contains(text: String, needle: String) -> Bool {
    return index_of(text, needle) >= 0
}

/// `concat` copies both inputs into one fresh block; the inputs stay valid.
pub fn concat(left: String, right: String) -> String {
    let left_width = len(left)
    let right_width = len(right)
    let total = left_width + right_width
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    if left_width > 0 {
        let head = memcpy(block, address_of(left), left_width)
    }
    if right_width > 0 {
        let tail_source = address_of(right)
        let tail_target: *mut U8 = unsafe { block + left_width }
        let tail = memcpy(tail_target, tail_source, right_width)
    }
    return build(block, total)
}

/// `slice` copies `[start, end)` out of `text` into a fresh block, clamping
/// both ends into range; a reversed or empty range yields the empty string.
pub fn slice(text: String, start: Int, end: Int) -> String {
    let text_width = len(text)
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
        let source: *const U8 = unsafe { address_of(text) + low }
        let copied = memcpy(block, source, total)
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
fn put_byte(block: *mut U8, index: Int, value: Int) -> Int {
    let slot: *mut U8 = unsafe { block + index }
    unsafe { *slot = value as U8; }
    return 0
}

/// `copy_range` copies `bytes` bytes from `source[source_offset..]` to
/// `target[target_offset..]`; a zero length copy touches nothing.
fn copy_range(target: *mut U8, target_offset: Int, source: String, source_offset: Int, bytes: Int) -> Int {
    if bytes > 0 {
        let destination: *mut U8 = unsafe { target + target_offset }
        let origin: *const U8 = unsafe { address_of(source) + source_offset }
        let copied = memcpy(destination, origin, bytes)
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

/// `last_index_of` reports the last byte offset where `needle` matches, or `-1`.
/// An empty needle reports the byte length, the last position the empty
/// substring matches at, mirroring `index_of`'s opening match at `0`.
pub fn last_index_of(text: String, needle: String) -> Int {
    let needle_width = len(needle)
    let text_width = len(text)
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
pub fn repeat(text: String, count: Int) -> String {
    let width = len(text)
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
        let copied = copy_range(block, index * width, text, 0, width)
        index = index + 1
    }
    return build(block, total)
}

/// `trim` drops the ASCII whitespace (space, tab, newline, carriage return)
/// around `text` and returns the remaining bytes as a fresh block; a text that
/// is all whitespace yields the empty string.
pub fn trim(text: String) -> String {
    let width = len(text)
    var low = 0
    while low < width && is_space_byte(byte_at_or(text, low)) {
        low = low + 1
    }
    var high = width
    while high > low && is_space_byte(byte_at_or(text, high - 1)) {
        high = high - 1
    }
    return slice(text, low, high)
}

/// `to_upper` maps `a..z` to `A..Z` and leaves every other byte alone: the
/// transform is ASCII only and never changes the byte length.
pub fn to_upper(text: String) -> String {
    let width = len(text)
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
        let stored = put_byte(block, index, value)
        index = index + 1
    }
    return build(block, width)
}

/// `to_lower` maps `A..Z` to `a..z` and leaves every other byte alone: the
/// transform is ASCII only and never changes the byte length.
pub fn to_lower(text: String) -> String {
    let width = len(text)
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
        let stored = put_byte(block, index, value)
        index = index + 1
    }
    return build(block, width)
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

/// `join_tail` is `join` over the `count` strings starting at `offset`,
/// which lets a caller join into the middle of a slot array.
pub fn join_tail(values: *const String, offset: Int, count: Int, separator: String) -> String {
    return join_window(values, offset, count, separator)
}

fn join_window(values: *const String, offset: Int, count: Int, separator: String) -> String {
    if count <= 0 {
        return build(reserve(0), 0)
    }
    let separator_width = len(separator)
    var total = 0
    var index = 0
    while index < count {
        if index > 0 {
            total = total + separator_width
        }
        let slot: *const String = unsafe { values + offset + index }
        let value: String = unsafe { *slot }
        total = total + len(value)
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
            let separator_copied = copy_range(block, position, separator, 0, separator_width)
            position = position + separator_width
        }
        let slot: *const String = unsafe { values + offset + index }
        let value: String = unsafe { *slot }
        let width = len(value)
        let value_copied = copy_range(block, position, value, 0, width)
        position = position + width
        index = index + 1
    }
    return build(block, total)
}

/// `join_two` is `join` for the common two value case, so callers that do
/// not already hold a slot array skip the allocation.
pub fn join_two(left: String, right: String, separator: String) -> String {
    let left_width = len(left)
    let separator_width = len(separator)
    let right_width = len(right)
    let total = left_width + separator_width + right_width
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    var position = 0
    let left_copied = copy_range(block, position, left, 0, left_width)
    position = position + left_width
    let separator_copied = copy_range(block, position, separator, 0, separator_width)
    position = position + separator_width
    let right_copied = copy_range(block, position, right, 0, right_width)
    position = position + right_width
    return build(block, position)
}

/// `count_matches` reports the number of non-overlapping occurrences, scanning
/// left to right; an empty needle matches between every byte, so the count is
/// `len(text) + 1`.
fn count_matches(text: String, needle: String) -> Int {
    let needle_width = len(needle)
    let text_width = len(text)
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
pub fn replace(text: String, needle: String, replacement: String) -> String {
    let needle_width = len(needle)
    let replacement_width = len(replacement)
    let text_width = len(text)
    let matches = count_matches(text, needle)
    if matches == 0 {
        return slice(text, 0, text_width)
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
            let replacement_copied = copy_range(block, position, replacement, 0, replacement_width)
            position = position + replacement_width
            if needle_width == 0 {
                let kept = byte_at_or(text, cursor)
                let stored = put_byte(block, position, kept)
                position = position + 1
                cursor = cursor + 1
            } else {
                cursor = cursor + needle_width
            }
        } else {
            let kept = byte_at_or(text, cursor)
            let stored = put_byte(block, position, kept)
            position = position + 1
            cursor = cursor + 1
        }
    }
    if needle_width == 0 {
        let trailing_copied = copy_range(block, position, replacement, 0, replacement_width)
        position = position + replacement_width
    }
    return build(block, total)
}

/// `split_count` reports how many pieces `split_into` would produce: one more
/// than the non-overlapping occurrence count, so a separator that never appears
/// yields `1`. An empty separator cuts between every byte, yielding
/// `len(text) + 1` pieces, the same convention `replace` uses for an empty
/// needle.
pub fn split_count(text: String, separator: String) -> Int {
    if len(separator) == 0 {
        return len(text) + 1
    }
    return count_matches(text, separator) + 1
}

/// `split_into` writes the pieces of `text` split on `separator` into the
/// caller's buffer of `String` slots, each piece a freshly allocated block, and
/// reports how many slots it used. It reports `-1` without writing anything
/// when `capacity` is smaller than `split_count`. This out-parameter shape
/// stands in for a `[String; N]` return, which cannot have a dynamic length.
pub fn split_into(text: String, separator: String, buffer: *mut String, capacity: Int) -> Int {
    let pieces = split_count(text, separator)
    if capacity < pieces {
        return 0 - 1
    }
    let separator_width = len(separator)
    let text_width = len(text)
    if separator_width == 0 {
        var index = 0
        while index < text_width {
            let piece = slice(text, index, index + 1)
            let slot: *mut String = unsafe { buffer + index }
            unsafe { *slot = piece }
            index = index + 1
        }
        let trailing = slice(text, text_width, text_width)
        let trailing_slot: *mut String = unsafe { buffer + text_width }
        unsafe { *trailing_slot = trailing }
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
            let piece = slice(text, start, cursor)
            let slot: *mut String = unsafe { buffer + written }
            unsafe { *slot = piece }
            written = written + 1
            cursor = cursor + separator_width
            start = cursor
        } else {
            cursor = cursor + 1
        }
    }
    let tail = slice(text, start, text_width)
    let tail_slot: *mut String = unsafe { buffer + written }
    unsafe { *tail_slot = tail }
    written = written + 1
    return written
}
