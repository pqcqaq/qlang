// Regression for `std.string`. A standalone `ramdon_tests` program has no package
// manifest, and `ql build <file>` rejects `imported value lowering` for a bare
// single file, so `use std.string.len as len` cannot be used here. Instead the
// byte-level helpers are inlined verbatim from `stdlib/packages/string/src/lib.ql`
// so this example still exercises the same `String` ABI end to end.
//
// `String` is a fat pointer (`{ ptr, i64 }`). Both fields are read through the
// value's own address, because `&x` is only available on local bindings and
// parameters. Every allocation is `malloc`-owned and never freed.
//
// Exit codes: 42 on success, one distinct code per failed assertion.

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

/// Reports the byte length, not the character count: the ABI stores bytes and
/// this example never decodes UTF-8.
fn len(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

fn is_empty(text: String) -> Bool {
    return len(text) == 0
}

fn byte_at(text: String, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= len(text) {
        return 0 - 1
    }
    return byte_at_or(text, index)
}

fn equal(left: String, right: String) -> Bool {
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

fn order(left: String, right: String) -> Int {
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

fn starts_with(text: String, prefix: String) -> Bool {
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

fn ends_with(text: String, suffix: String) -> Bool {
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

fn index_of(text: String, needle: String) -> Int {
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

fn contains(text: String, needle: String) -> Bool {
    return index_of(text, needle) >= 0
}

fn concat(left: String, right: String) -> String {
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

fn slice(text: String, start: Int, end: Int) -> String {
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

fn main() -> Int {
    let hello = "hello"
    let world = "world"

    // concat + len
    let greeting = concat(hello, world)
    if len(greeting) != 10 {
        return 1
    }
    if is_empty(greeting) {
        return 2
    }
    if !is_empty("") {
        return 3
    }

    // contains / index_of
    if !contains(greeting, "low") {
        return 4
    }
    if contains(greeting, "zzz") {
        return 5
    }
    if index_of(greeting, "wor") != 5 {
        return 6
    }
    if index_of(greeting, "zzz") != 0 - 1 {
        return 7
    }

    // slice + equal
    let tail = slice(greeting, 5, 10)
    if !equal(tail, world) {
        return 8
    }
    if equal(tail, hello) {
        return 9
    }
    let head = slice(greeting, 0, 5)
    if len(head) != 5 {
        return 10
    }

    // order
    if order(hello, world) != 0 - 1 {
        return 11
    }
    if order(world, hello) != 1 {
        return 12
    }
    if order(hello, hello) != 0 {
        return 13
    }

    // starts_with / ends_with
    if !starts_with(greeting, hello) {
        return 14
    }
    if !ends_with(greeting, world) {
        return 15
    }
    if starts_with(greeting, world) {
        return 16
    }
    if ends_with(greeting, hello) {
        return 17
    }

    // byte_at, including the out-of-range sentinel
    if byte_at(greeting, 0) != 104 {
        return 18
    }
    if byte_at(greeting, 9) != 100 {
        return 19
    }
    if byte_at(greeting, 10) != 0 - 1 {
        return 20
    }
    if byte_at(greeting, 0 - 1) != 0 - 1 {
        return 21
    }

    return 42
}
