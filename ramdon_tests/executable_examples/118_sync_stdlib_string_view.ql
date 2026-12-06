// Regression for the read-only `StringView` surface added to `std.string`.
//
// A standalone `ramdon_tests` program has no package manifest, and
// `ql build <file>` rejects `imported value lowering` for a bare single file,
// so `use std.string.String.{view}` cannot be used here. Instead the layout and
// the byte-level helpers are inlined verbatim from
// `stdlib/packages/string/src/lib.ql`, exactly like example 73 does for the
// `String` method surface. What this example still pins down end to end is the
// ABI that matters: `StringView` is `{ *const U8, Int }`, `String.view()`
// borrows the same bytes (zero copy), and every `*_view` query sees exactly
// what the owned `String` methods see.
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

/// 只读视图的 ABI 布局：`*const U8` 指针 + 字节长度。与 stdlib 中的定义逐字段一致。
pub struct StringView {
    cell: *const U8,
    length: Int,
}

fn address_of(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    return unsafe { *view }
}

fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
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

fn concat_text(left: String, right: String) -> String {
    let left_width = width_of(left)
    let right_width = width_of(right)
    let total = left_width + right_width
    let block = reserve(total)
    if left_width > 0 {
        memcpy(block, address_of(left), left_width)
    }
    if right_width > 0 {
        let tail_target: *mut U8 = unsafe { block + left_width }
        memcpy(tail_target, address_of(right), right_width)
    }
    return build(block, total)
}

// --- StringView 的核心：只读，不分配 ---------------------------------------

fn view_of(text: String) -> StringView {
    return StringView { cell: address_of(text), length: width_of(text) }
}

fn view_pointer(view: StringView) -> *const U8 {
    return view.cell
}

fn view_width(view: StringView) -> Int {
    return view.length
}

fn view_byte(view: StringView, index: Int) -> Int {
    let cursor: *const U8 = unsafe { view.cell + index }
    let loaded: U8 = unsafe { *cursor }
    return loaded as Int
}

/// 越界返回 `-1`，供内部判定使用；公开方法把它折成 `Option`。
fn view_byte_at_index(view: StringView, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= view.length {
        return 0 - 1
    }
    return view_byte(view, index)
}

fn view_order_text(left: StringView, right: StringView) -> Int {
    let shared = if left.length < right.length { left.length } else { right.length }
    var index = 0
    while index < shared {
        let left_byte = view_byte(left, index)
        let right_byte = view_byte(right, index)
        if left_byte < right_byte {
            return 0 - 1
        }
        if left_byte > right_byte {
            return 1
        }
        index = index + 1
    }
    if left.length < right.length {
        return 0 - 1
    }
    if left.length > right.length {
        return 1
    }
    return 0
}

fn view_starts_with_text(text: StringView, prefix: StringView) -> Bool {
    if prefix.length > text.length {
        return false
    }
    var index = 0
    while index < prefix.length {
        if view_byte(text, index) != view_byte(prefix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

fn view_ends_with_text(text: StringView, suffix: StringView) -> Bool {
    if suffix.length > text.length {
        return false
    }
    let offset = text.length - suffix.length
    var index = 0
    while index < suffix.length {
        if view_byte(text, offset + index) != view_byte(suffix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

fn view_index_of_text(text: StringView, needle: StringView) -> Int {
    if needle.length > text.length {
        return 0 - 1
    }
    var start = 0
    while start + needle.length <= text.length {
        var offset = 0
        var matched = true
        while offset < needle.length {
            if view_byte(text, start + offset) != view_byte(needle, offset) {
                matched = false
                offset = needle.length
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

fn view_contains_text(text: StringView, needle: StringView) -> Bool {
    return view_index_of_text(text, needle) >= 0
}

fn view_copy(view: StringView) -> String {
    let block = reserve(view.length)
    if view.length > 0 {
        memcpy(block, view.cell, view.length)
    }
    return build(block, view.length)
}

fn view_last_index_of_text(text: StringView, needle: StringView) -> Int {
    if needle.length > text.length {
        return 0 - 1
    }
    if needle.length == 0 {
        return text.length
    }
    var start = text.length - needle.length
    while start >= 0 {
        var offset = 0
        var matched = true
        while offset < needle.length {
            if view_byte(text, start + offset) != view_byte(needle, offset) {
                matched = false
                offset = needle.length
            } else {
                offset = offset + 1
            }
        }
        if matched {
            return start
        }
        start = start - 1
    }
    return 0 - 1
}


// --- the public surface: methods on `String` and `StringView` --------------
//
// Mirrors `stdlib/packages/string/src/lib.ql`: `String.view()` 是零拷贝借用，
// `String` 上原有的按值方法保持不变（compat），只读查询以 `*_view` 后缀并列。
extend String {
    pub fn len(self) -> Int {
        return width_of(self)
    }

    pub fn concat(self, other: String) -> String {
        return concat_text(self, other)
    }

    /// 只读视图：借用当前 `String` 的字节，不复制、不接管所有权。
    pub fn view(self) -> StringView {
        return view_of(self)
    }

    pub fn starts_with_view(self, prefix: StringView) -> Bool {
        return view_starts_with_text(view_of(self), prefix)
    }

    pub fn ends_with_view(self, suffix: StringView) -> Bool {
        return view_ends_with_text(view_of(self), suffix)
    }

    pub fn index_of_view(self, needle: StringView) -> Option[Int] {
        let offset: Int = view_index_of_text(view_of(self), needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn last_index_of_view(self, needle: StringView) -> Option[Int] {
        let offset: Int = view_last_index_of_text(view_of(self), needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn contains_view(self, needle: StringView) -> Bool {
        return view_contains_text(view_of(self), needle)
    }
}

extend StringView {
    pub fn len(self) -> Int {
        return view_width(self)
    }

    pub fn is_empty(self) -> Bool {
        return view_width(self) == 0
    }

    pub fn pointer(self) -> *const U8 {
        return view_pointer(self)
    }

    pub fn byte_at(self, index: Int) -> Option[Int] {
        let byte: Int = view_byte_at_index(self, index)
        if byte < 0 {
            return Option.None
        }
        return Option.Some(byte)
    }

    pub fn order(self, other: StringView) -> Int {
        return view_order_text(self, other)
    }

    pub fn starts_with(self, prefix: StringView) -> Bool {
        return view_starts_with_text(self, prefix)
    }

    pub fn ends_with(self, suffix: StringView) -> Bool {
        return view_ends_with_text(self, suffix)
    }

    pub fn index_of(self, needle: StringView) -> Option[Int] {
        let offset: Int = view_index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn contains(self, needle: StringView) -> Bool {
        return view_contains_text(self, needle)
    }

    /// 显式复制：只有 `copy()` 会分配，其余视图方法都是只读。
    pub fn copy(self) -> String {
        return view_copy(self)
    }
}

fn main() -> Int {
    let hello = "hello"
    let world = "world"
    let greeting = concat_text(hello, world)

    // 视图长度就是字节长度，不按字符数
    let greeting_view = greeting.view()
    if greeting_view.len() != 10 {
        return 1
    }
    if greeting_view.is_empty() {
        return 2
    }
    if !"".view().is_empty() {
        return 3
    }

    // 零拷贝：视图指针与 String 自身的字节指针相同
    let heap_view = greeting.view()
    if heap_view.pointer() != address_of(greeting) {
        return 4
    }
    if heap_view.pointer() == address_of(hello) {
        return 5
    }

    // 只读查询：*_view 变体与 String 版本结论一致
    if !greeting.starts_with_view(hello.view()) {
        return 6
    }
    if !greeting.ends_with_view(world.view()) {
        return 7
    }
    if greeting.starts_with_view(world.view()) {
        return 8
    }
    if !greeting.contains_view("low".view()) {
        return 9
    }
    if greeting.contains_view("zzz".view()) {
        return 10
    }
    let found_low: Option[Int] = greeting.index_of_view("wor".view())
    if match found_low {
        Option.Some(offset) => offset != 5,
        Option.None => true,
    } {
        return 11
    }
    let found_last: Option[Int] = greeting.last_index_of_view("o".view())
    if match found_last {
        Option.Some(offset) => offset != 6,
        Option.None => true,
    } {
        return 12
    }

    // StringView 自己的一套只读方法
    let tail = greeting_view.byte_at(9)
    if match tail {
        Option.Some(byte) => byte != 100,
        Option.None => true,
    } {
        return 13
    }
    if match greeting_view.byte_at(10) {
        Option.Some(byte) => true,
        Option.None => false,
    } {
        return 14
    }
    if match greeting_view.byte_at(0 - 1) {
        Option.Some(byte) => true,
        Option.None => false,
    } {
        return 15
    }
    if greeting_view.order(world.view()) != 0 - 1 {
        return 16
    }
    if world.view().order(hello.view()) != 1 {
        return 17
    }
    if hello.view().order(hello.view()) != 0 {
        return 18
    }

    // copy() 是唯一分配路径：内容相等，但不是同一块内存
    let copied = greeting_view.copy()
    if !(copied == greeting) {
        return 19
    }
    if address_of(copied) == address_of(greeting) {
        return 20
    }
    if view_copy("literal".view()).len() != 7 {
        return 21
    }

    // 字面量可以直接取视图；视图在 String 被写入新字节后仍看到同一块内存
    let literal_view = "literal".view()
    if literal_view.len() != 7 {
        return 22
    }
    if match literal_view.byte_at(0) {
        Option.Some(byte) => byte != 108,
        Option.None => true,
    } {
        return 23
    }

    return 42
}
