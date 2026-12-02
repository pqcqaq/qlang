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

pub enum Option[T] {
    Some(T),
    None,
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
fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

fn is_empty_text(text: String) -> Bool {
    return width_of(text) == 0
}

fn byte_at_index(text: String, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= width_of(text) {
        return 0 - 1
    }
    return byte_at_or(text, index)
}

fn order_text(left: String, right: String) -> Int {
    let left_width = width_of(left)
    let right_width = width_of(right)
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

fn concat_text(left: String, right: String) -> String {
    let left_width = width_of(left)
    let right_width = width_of(right)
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
    if total > 0 {
        let source: *const U8 = unsafe { address_of(text) + low }
        let copied = memcpy(block, source, total)
    }
    return build(block, total)
}


// --- the public surface: methods on `String` ------------------------------
//
// This example mirrors `stdlib/packages/string/src/lib.ql`: the byte-level
// helpers above are the private ones, and these are the methods a caller sees.
// Rule 1 of `docs/design/stdlib-api.md` (the receiver is the operated
// value), rule 5 (a read that can miss returns `Option`, never `-1`), and
// rule 6 (`equal` is gone: `==` compares two `String`s already).
//
// The `Option` here is a local enum, not `std.option.Option`: a standalone
// `ramdon_tests` file cannot import a package, so the example declares the
// shape it wants to exercise. `extend String` itself does work in a bare
// file, which is what makes this example a regression for the method surface
// rather than for a copy of it.
extend String {
    pub fn len(self) -> Int {
        return width_of(self)
    }

    pub fn is_empty(self) -> Bool {
        return width_of(self) == 0
    }

    pub fn byte_at(self, index: Int) -> Option[Int] {
        let byte: Int = byte_at_index(self, index)
        if byte < 0 {
            return Option.None
        }
        return Option.Some(byte)
    }

    pub fn order(self, other: String) -> Int {
        return order_text(self, other)
    }

    pub fn starts_with(self, prefix: String) -> Bool {
        return starts_with_text(self, prefix)
    }

    pub fn ends_with(self, suffix: String) -> Bool {
        return ends_with_text(self, suffix)
    }

    pub fn index_of(self, needle: String) -> Option[Int] {
        let offset: Int = index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn contains(self, needle: String) -> Bool {
        return contains_text(self, needle)
    }

    pub fn concat(self, other: String) -> String {
        return concat_text(self, other)
    }

    pub fn slice(self, start: Int, end: Int) -> String {
        return slice_text(self, start, end)
    }
}

fn main() -> Int {
    let hello = "hello"
    let world = "world"

    // concat + len, in member syntax
    let greeting = hello.concat(world)
    if greeting.len() != 10 {
        return 1
    }
    if greeting.is_empty() {
        return 2
    }
    if !"".is_empty() {
        return 3
    }

    // contains / index_of: the miss is an `Option` now, not `-1`
    if !greeting.contains("low") {
        return 4
    }
    if greeting.contains("zzz") {
        return 5
    }
    let found_low: Option[Int] = greeting.index_of("wor")
    if match found_low {
        Option.Some(offset) => offset != 5,
        Option.None => true,
    } {
        return 6
    }
    let absent: Option[Int] = greeting.index_of("zzz")
    if match absent {
        Option.Some(offset) => true,
        Option.None => false,
    } {
        return 7
    }

    // slice + `==` (rule 6: `equal` would wrap the language)
    let tail = greeting.slice(5, 10)
    if !(tail == world) {
        return 8
    }
    if tail == hello {
        return 9
    }
    let head = greeting.slice(0, 5)
    if head.len() != 5 {
        return 10
    }

    // order: three way, so it is not a miss and stays an `Int`
    if hello.order(world) != 0 - 1 {
        return 11
    }
    if world.order(hello) != 1 {
        return 12
    }
    if hello.order(hello) != 0 {
        return 13
    }

    // starts_with / ends_with
    if !greeting.starts_with(hello) {
        return 14
    }
    if !greeting.ends_with(world) {
        return 15
    }
    if greeting.starts_with(world) {
        return 16
    }
    if greeting.ends_with(hello) {
        return 17
    }

    // byte_at: in range is `Some`, out of range is `None`
    let first_byte: Option[Int] = greeting.byte_at(0)
    if match first_byte {
        Option.Some(byte) => byte != 104,
        Option.None => true,
    } {
        return 18
    }
    let last_byte: Option[Int] = greeting.byte_at(9)
    if match last_byte {
        Option.Some(byte) => byte != 100,
        Option.None => true,
    } {
        return 19
    }
    let past_end: Option[Int] = greeting.byte_at(10)
    if match past_end {
        Option.Some(byte) => true,
        Option.None => false,
    } {
        return 20
    }
    let before_start: Option[Int] = greeting.byte_at(0 - 1)
    if match before_start {
        Option.Some(byte) => true,
        Option.None => false,
    } {
        return 21
    }

    return 42
}
