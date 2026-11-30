package std.string

// Byte oriented string operations over the built-in `String` (`{ ptr, i64 }`).
//
// `String` is a fat pointer: a data pointer followed by the byte length. Both
// fields are read through the value's own address, because `&x` is only
// available on local bindings and parameters.
//
// Every allocation below is `malloc`-owned and never freed: the language has no
// destructor and no ownership transfer for a foreign block, so the caller owns
// whatever a function here returns.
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
/// result still carries a non-null data pointer.
fn reserve(bytes: Int) -> *mut U8 {
    if bytes > 0 {
        return malloc(bytes)
    }
    return malloc(1)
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
    if total > 0 {
        let source: *const U8 = unsafe { address_of(text) + low }
        let copied = memcpy(block, source, total)
    }
    return build(block, total)
}


