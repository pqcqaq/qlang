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

impl CapacityError {
    /// 与其余 stdlib 错误枚举同一约定：0 是成功，每个变体一个稳定正整数。
    /// 保留这个入口是为了四个错误枚举的调用方式一致，而不是因为这个包
    /// 需要退出码。
    pub fn code(&self) -> Int {
        return match self {
            CapacityError.TooSmall => 1,
        }
    }
}

extern "c" {
    fn malloc(bytes: Int) -> *mut U8
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8
    fn abort() -> Never
}

fn address_of(text: String) -> *const U8 {
    let view: *const *const U8 = unsafe {
        (&text) as *const *const U8
    }
    return unsafe {
        *view
    }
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

// --- 只读视图：`StringView` ------------------------------------------------
//
// `StringView` 与 `String` 的 ABI 相同，都是 `{ 数据指针, 字节长度 }`，但它
// 只读、没有析构、也没有任何释放入口：取得视图不复制字节，也不转移所有权，
// 底层块仍由原来的 `String` 持有。因此 `view` 只用于「只是读一下」的调用
// 点；凡是会返回新块（`concat`/`slice`/`trim`/...）或需要转移所有权的入口
// 仍以 `String` 为准。二者之间没有隐式转换：字面量要先写 `"abc".view()`，
// 把视图传给 `String` 参数是类型错误，把 `String` 传给视图参数也是类型
// 错误。视图的读取函数与 `String` 的同名方法同口径（字节、不解释 UTF-8）。
pub struct StringView {
    cell: *const U8,
    length: Int,
}

impl StringView {
    /// 字节长度，与 `String.len` 同口径：不解释 UTF-8。
    pub fn len(&self) -> Int {
        return view_width(self)
    }

    pub fn is_empty(&self) -> Bool {
        return view_width(self) == 0
    }

    /// 视图的数据指针（`{ ptr, i64 }` 的第一半），可以交给 C 函数；
    /// 视图本身不给调用方释放这块内存。
    pub fn pointer(&self) -> *const U8 {
        return view_pointer(self)
    }

    /// 越界返回 `Option.None`，与 `String.byte_at` 一致。
    pub fn byte_at(&self, index: Int) -> Option[Int] {
        return view_offset_option(view_byte_at_index(self, index))
    }

    pub fn order(&self, other: StringView) -> Int {
        return view_order_text(self, other)
    }

    pub fn starts_with(&self, prefix: StringView) -> Bool {
        return view_starts_with_text(self, prefix)
    }

    pub fn ends_with(&self, suffix: StringView) -> Bool {
        return view_ends_with_text(self, suffix)
    }

    pub fn index_of(&self, needle: StringView) -> Option[Int] {
        return view_offset_option(view_index_of_text(self, needle))
    }

    pub fn last_index_of(&self, needle: StringView) -> Option[Int] {
        return view_offset_option(view_last_index_of_text(self, needle))
    }

    pub fn contains(&self, needle: StringView) -> Bool {
        return view_contains_text(self, needle)
    }

    pub fn split_count(&self, separator: StringView) -> Int {
        return view_split_count_text(self, separator)
    }

    /// 把视图覆盖的字节复制成一块新的 `String`，由调用方拥有并负责用
    /// `std.io.free_string` 释放；这是只读世界把所有权交出去的那一步。
    pub fn copy(&self) -> String {
        return view_copy(self)
    }

    // --- 词法面：偏移查询与只读切片 ---------------------------------------
    //
    // 与 `String` 上的自由函数（`find`/`find_from`/`rfind`/
    // `index_of_byte`/`slice`/`trim`/`trim_start`/`trim_end`）同名同值：
    // 自由函数吃两个 `String` 并自己折成视图，这里直接吃视图，所以扫描器
    // 可以链式切词而不复制任何字节。返回视图的方法只借用同一块内存，生命
    // 周期与产生它的视图相同（见各方法文档）。

    /// `find` 的视图版本：`needle` 首次出现的位置，未命中 `-1`；空针命中
    /// `0`。
    pub fn find(&self, needle: StringView) -> Int {
        return view_index_of_text(self, needle)
    }

    /// `find_from` 的视图版本：从 `start` 起找，未命中 `-1`；`start` 为负
    /// 按 `0`，空针在 `start` 处命中。
    pub fn find_from(&self, needle: StringView, start: Int) -> Int {
        return view_find_from_text(self, needle, start)
    }

    /// `rfind` 的视图版本：最后一次出现的位置，未命中 `-1`；空针返回长度。
    pub fn rfind(&self, needle: StringView) -> Int {
        return view_last_index_of_text(self, needle)
    }

    /// `index_of_byte` 的视图版本：首个等于 `byte` 的位置，未命中 `-1`。
    pub fn index_of_byte(&self, byte: Int) -> Int {
        return view_index_of_byte_text(self, byte)
    }

    /// `slice` 的视图版本：`[start, start + length)` 的子视图；越界（负
    /// start / 负 length / `start + length > len`）`abort`。
    ///
    /// 零拷贝：返回的视图借用 `self` 指向的同一块内存，`self` 的原块必须
    /// 比视图活得久；视图不拥有内存、没有释放入口。
    pub fn slice(&self, start: Int, length: Int) -> StringView {
        return view_slice_checked(self, start, length)
    }

    /// 去两端 ASCII 空白（空格、`\t`、`\n`、`\r`）后的子视图；全空白得到
    /// 空视图。零拷贝，生命周期同 `slice`。
    pub fn trim(&self) -> StringView {
        return view_trim_text(self)
    }

    /// 只去左端 ASCII 空白后的子视图，零拷贝。
    pub fn trim_start(&self) -> StringView {
        return view_trim_start_text(self)
    }

    /// 只去右端 ASCII 空白后的子视图，零拷贝。
    pub fn trim_end(&self) -> StringView {
        return view_trim_end_text(self)
    }
}

/// 从 `String` 取得视图：只读它的两个字段，不复制字节，也不改变所有权。
fn view_of(text: String) -> StringView {
    let pointer: *const U8 = address_of(text)
    let length: Int = width_of(text)
    return StringView { cell: pointer, length: length }
}

fn view_pointer(view: StringView) -> *const U8 {
    return view.cell
}

fn view_width(view: StringView) -> Int {
    return view.length
}

/// 视图上的无检查取字节（私有）：越界是调用方已经排除过的前置条件。
fn view_byte(view: StringView, index: Int) -> Int {
    let base: *const U8 = view.cell
    let slot: *const U8 = unsafe {
        base + index
    }
    let value: U8 = unsafe {
        *slot
    }
    return value as Int
}

/// `byte_at` 在视图上的索引检查，未命中给 `-1`；`-1` 只留在私有 helper 里，
/// 公开面（`StringView.byte_at` / `String.byte_at`）把它折成 `Option`。
fn view_byte_at_index(view: StringView, index: Int) -> Int {
    if index < 0 {
        return 0 - 1
    }
    if index >= view_width(view) {
        return 0 - 1
    }
    return view_byte(view, index)
}

/// 把「未命中给 `-1`」的私有结果折成公开的 `Option`，只读入口共用。
fn view_offset_option(offset: Int) -> Option[Int] {
    if offset < 0 {
        return Option.None
    }
    return Option.Some(offset)
}

/// 视图上的字典序三路比较，折叠成 `-1` / `0` / `1`，与 `String.order` 同值。
fn view_order_text(left: StringView, right: StringView) -> Int {
    let left_width = view_width(left)
    let right_width = view_width(right)
    let shared = if left_width < right_width {
        left_width
    } else {
        right_width
    }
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
    if left_width < right_width {
        return 0 - 1
    }
    if left_width > right_width {
        return 1
    }
    return 0
}

fn view_starts_with_text(text: StringView, prefix: StringView) -> Bool {
    let prefix_width = view_width(prefix)
    if prefix_width > view_width(text) {
        return false
    }
    var index = 0
    while index < prefix_width {
        if view_byte(text, index) != view_byte(prefix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

fn view_ends_with_text(text: StringView, suffix: StringView) -> Bool {
    let suffix_width = view_width(suffix)
    let text_width = view_width(text)
    if suffix_width > text_width {
        return false
    }
    let offset = text_width - suffix_width
    var index = 0
    while index < suffix_width {
        if view_byte(text, offset + index) != view_byte(suffix, index) {
            return false
        }
        index = index + 1
    }
    return true
}

/// 视图上的 `index_of`：空针在 `0` 处命中，未命中给 `-1`（私有）。
fn view_index_of_text(text: StringView, needle: StringView) -> Int {
    let needle_width = view_width(needle)
    let text_width = view_width(text)
    if needle_width > text_width {
        return 0 - 1
    }
    var start = 0
    while start + needle_width <= text_width {
        var offset = 0
        var matched = true
        while offset < needle_width {
            if view_byte(text, start + offset) != view_byte(needle, offset) {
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

fn view_contains_text(text: StringView, needle: StringView) -> Bool {
    return view_index_of_text(text, needle) >= 0
}

/// 视图上 `matches_at` 的对应物：`needle`（宽度已算好）是否从 `start` 开始。
fn view_matches_at(text: StringView, start: Int, needle: StringView, needle_width: Int) -> Bool {
    var offset = 0
    while offset < needle_width {
        if view_byte(text, start + offset) != view_byte(needle, offset) {
            return false
        }
        offset = offset + 1
    }
    return true
}

/// 视图上的 `last_index_of`：空针报字节长度，未命中给 `-1`（私有）。
fn view_last_index_of_text(text: StringView, needle: StringView) -> Int {
    let needle_width = view_width(needle)
    let text_width = view_width(text)
    if needle_width > text_width {
        return 0 - 1
    }
    var start = text_width - needle_width
    while start >= 0 {
        if view_matches_at(text, start, needle, needle_width) {
            return start
        }
        start = start - 1
    }
    return 0 - 1
}

/// 视图上的不重叠出现次数：空针报 `len + 1`。
fn view_count_matches_text(text: StringView, needle: StringView) -> Int {
    let needle_width = view_width(needle)
    let text_width = view_width(text)
    if needle_width == 0 {
        return text_width + 1
    }
    var matches = 0
    var start = 0
    while start + needle_width <= text_width {
        if view_matches_at(text, start, needle, needle_width) {
            matches = matches + 1
            start = start + needle_width
        } else {
            start = start + 1
        }
    }
    return matches
}

/// 视图上的 `split_count`：分隔符不出现报 `1`，空分隔符报 `len + 1`。
fn view_split_count_text(text: StringView, separator: StringView) -> Int {
    if view_width(separator) == 0 {
        return view_width(text) + 1
    }
    return view_count_matches_text(text, separator) + 1
}

/// 把视图覆盖的字节复制成一块新 `String`；视图本身不受影响，结果归调用方。
fn view_copy(text: StringView) -> String {
    let width = view_width(text)
    let block = reserve(width)
    if block == none {
        return no_string()
    }
    if width > 0 {
        memcpy(block, view_pointer(text), width)
    }
    return build(block, width)
}

/// `byte_at`'s index check with `-1` for a miss. The `-1` stays under the
/// public surface: `String.byte_at` turns it into `Option` (rule 5), and `-1`
/// is the shape that keeps this helper's callers in `Int` arithmetic. The
/// check itself lives in `view_byte_at_index`: `String` 入口只把接收者折成
/// 视图再走同一条路径，字节语义只有一份。
fn byte_at_index(text: String, index: Int) -> Int {
    return view_byte_at_index(view_of(text), index)
}

/// order is the lexicographic three way comparison, folded to `-1` / `0` /
/// `1` so callers only depend on the sign. `String` 参数只在这里折成视图，
/// 实际比较由 `view_order_text` 完成。
fn order_text(left: String, right: String) -> Int {
    return view_order_text(view_of(left), view_of(right))
}

fn starts_with_text(text: String, prefix: String) -> Bool {
    return view_starts_with_text(view_of(text), view_of(prefix))
}

fn ends_with_text(text: String, suffix: String) -> Bool {
    return view_ends_with_text(view_of(text), view_of(suffix))
}

/// The first byte offset where `needle` matches, or `-1` for a miss (private;
/// `String.index_of` turns it into `Option`). An empty needle matches at `0`,
/// following the empty substring convention.
fn index_of_text(text: String, needle: String) -> Int {
    return view_index_of_text(view_of(text), view_of(needle))
}

fn contains_text(text: String, needle: String) -> Bool {
    return view_contains_text(view_of(text), view_of(needle))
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
/// starts at `start`; an empty needle matches at every in-range start. 纯字节
/// 比较只有 `view_matches_at` 一份，`String` 入口折成视图后转过去。
fn matches_at(text: String, start: Int, needle: String, needle_width: Int) -> Bool {
    return view_matches_at(view_of(text), start, view_of(needle), needle_width)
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

// --- 词法面：视图上的偏移查询与只读切片 --------------------------------
//
// 这一节是 lexer 级扫描的最小面：按字节找位置、按区间切只读子视图、剥
// ASCII 空白。全部零拷贝、不分配、不转移所有权。
//
// 越界切片在这里是调用方算错了，不是数据缺失：唯一的出口是 `abort`
// （libc 的进程终止），而不是像 `byte_at` 那样返回 `Option`。返回空视图
// 会让扫描器静默偏一位继续跑，比当场终止更难查。

/// 视图上 `[start, start + length)` 的子视图；调用方已经保证区间在界内，
/// 这里不再检查。
fn view_range(view: StringView, start: Int, length: Int) -> StringView {
    let base: *const U8 = view.cell
    let cell: *const U8 = unsafe {
        base + start
    }
    return StringView { cell: cell, length: length }
}

/// 视图上的 `find_from`：从 `start` 起找第一个命中位置（`start` 为负按
/// `0`），未命中给 `-1`。空针在 `start` 处命中，`start == len` 也算命中；
/// 越过长度则不命中。
fn view_find_from_text(text: StringView, needle: StringView, start: Int) -> Int {
    let text_width = view_width(text)
    let needle_width = view_width(needle)
    var cursor = start
    if cursor < 0 {
        cursor = 0
    }
    if needle_width > text_width {
        return 0 - 1
    }
    if cursor > text_width {
        return 0 - 1
    }
    if needle_width == 0 {
        return cursor
    }
    while cursor + needle_width <= text_width {
        if view_matches_at(text, cursor, needle, needle_width) {
            return cursor
        }
        cursor = cursor + 1
    }
    return 0 - 1
}

/// 视图上首个等于 `byte` 的字节位置；未命中给 `-1`。`byte` 不在
/// `0..=255` 时也按未命中处理：那不是任何字节，调用方传错了值。
fn view_index_of_byte_text(text: StringView, byte: Int) -> Int {
    if byte < 0 {
        return 0 - 1
    }
    if byte > 255 {
        return 0 - 1
    }
    let width = view_width(text)
    var cursor = 0
    while cursor < width {
        if view_byte(text, cursor) == byte {
            return cursor
        }
        cursor = cursor + 1
    }
    return 0 - 1
}

/// `view_range` 的带界检查版本：负 start、负 length、`start > len`、
/// `start + length > len` 都 `abort`。先检查再切片，所以不会发生指针
/// 算术溢出。
fn view_slice_checked(text: StringView, start: Int, length: Int) -> StringView {
    let width = view_width(text)
    if start < 0 {
        abort()
    }
    if length < 0 {
        abort()
    }
    if start > width {
        abort()
    }
    if length > width - start {
        abort()
    }
    return view_range(text, start, length)
}

fn view_trim_start_text(text: StringView) -> StringView {
    let width = view_width(text)
    var low = 0
    while low < width && is_space_byte(view_byte(text, low)) {
        low = low + 1
    }
    return view_range(text, low, width - low)
}

fn view_trim_end_text(text: StringView) -> StringView {
    let width = view_width(text)
    var high = width
    while high > 0 && is_space_byte(view_byte(text, high - 1)) {
        high = high - 1
    }
    return view_range(text, 0, high)
}

fn view_trim_text(text: StringView) -> StringView {
    let width = view_width(text)
    var low = 0
    while low < width && is_space_byte(view_byte(text, low)) {
        low = low + 1
    }
    var high = width
    while high > low && is_space_byte(view_byte(text, high - 1)) {
        high = high - 1
    }
    return view_range(text, low, high - low)
}

/// The last byte offset where `needle` matches, or `-1` for a miss (private;
/// `String.last_index_of` turns it into `Option`). An empty needle reports the
/// byte length, the last position the empty substring matches at, mirroring
/// `index_of`'s opening match at `0`.
fn last_index_of_text(text: String, needle: String) -> Int {
    return view_last_index_of_text(view_of(text), view_of(needle))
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

/// `pad_text` copies `text` into a fresh caller owned block of `max(width, len)`
/// bytes and fills the shorter side with the byte `fill`.
fn pad_text(text: String, width: Int, fill: Int, left: Bool) -> String {
    let length = width_of(text)
    var total = width
    if total < length {
        total = length
    }
    let block = reserve(total)
    if block == none {
        return no_string()
    }
    let padding = total - length
    var text_offset = 0
    if left {
        text_offset = padding
    }
    if length > 0 {
        copy_range(block, text_offset, text, 0, length)
    }
    var cursor = 0
    if left == false {
        cursor = length
    }
    var limit = total
    if left {
        limit = padding
    }
    while cursor < limit {
        put_byte(block, cursor, fill)
        cursor = cursor + 1
    }
    return build(block, total)
}

/// `trim` drops the ASCII whitespace (space, tab, newline, carriage return)
/// around `text` and returns the remaining bytes as a fresh block; a text that
/// is all whitespace yields the empty string.
fn trim_text(text: String) -> String {
    let width = width_of(text)
    var low = 0
    while low < width && is_space_byte(text[low]) {
        low = low + 1
    }
    var high = width
    while high > low && is_space_byte(text[high - 1]) {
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
        var value = text[index]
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
        var value = text[index]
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

/// `join` copies the `N` strings of `values` into one fresh block with
/// `separator` between neighbours, reporting the block through the return value;
/// an array of length zero yields the empty string and one value is copied
/// without a separator.
///
/// Each slot holds one `String` (`{ ptr, i64 }`) and the strings themselves
/// stay valid; the result is a fresh block the caller owns.
pub fn join[N](values: [String; N], separator: String) -> String {
    let count: Int = N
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
            &values[index]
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
            &values[index]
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

// --- 词法面：`String` 上的自由函数门面 -----------------------------------
//
// 这一组是词法扫描的 UNIX 形状：`find(haystack, needle)` 直接吃两个
// `String`，返回 `Int` 偏移（未命中 `-1`），于是扫描器可以在 `Int` 上做
// 算术（`hit - cursor`）而不用每一步包一层 `match`。它们是 `StringView`
// 同名方法的门面：参数先折成视图（零拷贝）再委托，两边同值。
//
// 为什么允许 `-1`：`docs/design/stdlib-api.md` 规则 5 说公开面「可能落空
// 的读返回 `Option`」，但扫描器把未命中当顺序扫描的终止条件，不是失败；
// 这是规则 5 在本包词法面上的显式例外。现有的 `index_of`/
// `last_index_of` 保持 `Option`，两套并存，调用点按需选。
//
// 返回视图的 `slice`/`trim*` 只借用、不复制、不拥有、不需要释放：视图的
// 生命周期不会超过 `text` 的块，调用方必须让 `text` 活到视图用完为止；
// `text` 的块被释放或搬走之后视图就悬垂了（编译器不检查）。写 `text` 的
// 字节（`set_byte`）会从视图里看到新值，因为视图就是同一块内存。

/// ### `find(haystack, needle) -> Int`
///
/// `needle` 首次出现的位置；没有返回 `-1`；空 `needle` 命中 `0`。
/// 零拷贝，只读。
pub fn find(haystack: String, needle: String) -> Int {
    return view_index_of_text(view_of(haystack), view_of(needle))
}

/// ### `find_from(haystack, needle, start) -> Int`
///
/// 从 `start` 起找第一个命中；`start` 为负按 `0`，越过 `haystack` 长度
/// 返回 `-1`；空 `needle` 命中 `max(start, 0)`。
pub fn find_from(haystack: String, needle: String, start: Int) -> Int {
    return view_find_from_text(view_of(haystack), view_of(needle), start)
}

/// ### `rfind(haystack, needle) -> Int`
///
/// `needle` 最后一次出现的位置；没有返回 `-1`；空 `needle` 返回长度。
pub fn rfind(haystack: String, needle: String) -> Int {
    return view_last_index_of_text(view_of(haystack), view_of(needle))
}

/// ### `index_of_byte(haystack, byte) -> Int`
///
/// 首个等于 `byte` 的字节位置；没有返回 `-1`；`byte` 不在 `0..=255` 时
/// 也返回 `-1`（那不是任何字节）。
pub fn index_of_byte(haystack: String, byte: Int) -> Int {
    return view_index_of_byte_text(view_of(haystack), byte)
}

/// ### `slice(text, start, length) -> StringView`
///
/// 左闭右开区间 `[start, start + length)` 的只读视图；`start < 0`、
/// `length < 0`、`start > len`、`start + length > len` 都 `abort`（trap），
/// 不返回空视图。
///
/// 零拷贝：视图借用 `text` 的块，`text` 必须比视图活得久；视图不拥有内存、
/// 不用 `std.io.free_string` 释放，`text` 的块被释放后视图即悬垂。
pub fn slice(text: String, start: Int, length: Int) -> StringView {
    return view_slice_checked(view_of(text), start, length)
}

/// ### `trim(text) -> StringView`
///
/// 去掉两端 ASCII 空白（空格、`\t`、`\n`、`\r`）后的只读视图；全空白得到
/// 空视图。零拷贝，生命周期同 `slice`。
pub fn trim(text: String) -> StringView {
    return view_trim_text(view_of(text))
}

/// ### `trim_start(text) -> StringView`
///
/// 只去左端 ASCII 空白后的只读视图。零拷贝，生命周期同 `slice`。
pub fn trim_start(text: String) -> StringView {
    return view_trim_start_text(view_of(text))
}

/// ### `trim_end(text) -> StringView`
///
/// 只去右端 ASCII 空白后的只读视图。零拷贝，生命周期同 `slice`。
pub fn trim_end(text: String) -> StringView {
    return view_trim_end_text(view_of(text))
}

/// `count_matches` reports the number of non-overlapping occurrences, scanning
/// left to right; an empty needle matches between every byte, so the count is
/// `width_of(text) + 1`.
fn count_matches(text: String, needle: String) -> Int {
    return view_count_matches_text(view_of(text), view_of(needle))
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
                let kept = text[cursor]
                put_byte(block, position, kept)
                position = position + 1
                cursor = cursor + 1
            } else {
                cursor = cursor + needle_width
            }
        } else {
            let kept = text[cursor]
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
    return view_split_count_text(view_of(text), view_of(separator))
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
// this file as private helpers: they take the receiver by value, so a method
// that already holds a `&self` receiver loads it once and passes that copy on.
// A method that only reads the receiver is `&self` rather than `self`, so a
// `let` binding or a temporary can call it.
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
    /// `len` answers the other half. `address_of` reads the same half through
    /// the receiver's own address.
    pub fn cell(&self) -> *const U8 {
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
    pub fn len(&self) -> Int {
        return width_of(self)
    }

    pub fn is_empty(&self) -> Bool {
        return width_of(self) == 0
    }

    /// The byte at `index`, or `Option.None` when `index` is out of range --
    /// `-1` used to stand for the miss and could collide with no byte value,
    /// but it also read as "program failed" in a process exit code.
    pub fn byte_at(&self, index: Int) -> Option[Int] {
        let byte: Int = byte_at_index(self, index)
        if byte < 0 {
            return Option.None
        }
        return Option.Some(byte)
    }

    /// The lexicographic three way comparison, `-1` / `0` / `1`. The three
    /// values are the comparison's own result, not a miss: `starts_with`,
    /// `ends_with` and the sort call sites depend on the sign only.
    pub fn order(&self, other: String) -> Int {
        return order_text(self, other)
    }

    pub fn starts_with(&self, prefix: String) -> Bool {
        return starts_with_text(self, prefix)
    }

    pub fn ends_with(&self, suffix: String) -> Bool {
        return ends_with_text(self, suffix)
    }

    /// The first byte offset where `needle` matches, or `Option.None`. An
    /// empty needle matches at `0`, the empty substring convention.
    pub fn index_of(&self, needle: String) -> Option[Int] {
        let offset: Int = index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    /// The last byte offset where `needle` matches, or `Option.None`. An empty
    /// needle reports the byte length, the last position it matches at.
    pub fn last_index_of(&self, needle: String) -> Option[Int] {
        let offset: Int = last_index_of_text(self, needle)
        if offset < 0 {
            return Option.None
        }
        return Option.Some(offset)
    }

    pub fn contains(&self, needle: String) -> Bool {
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

    /// `pad_left` pads the receiver on the left with the byte `fill` to `width`
    /// bytes in a fresh caller owned block; a wider receiver is copied, never cut.
    pub fn pad_left(self, width: Int, fill: Int) -> String {
        return pad_text(self, width, fill, true)
    }

    /// `pad_right` is `pad_left` with the filling on the right; caller owned.
    pub fn pad_right(self, width: Int, fill: Int) -> String {
        return pad_text(self, width, fill, false)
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

    // --- 只读视图入口 -------------------------------------------------------
    //
    // `view` 与 `*_view` 是「只读」这一半的入口：它们不分配、不转移所有权，
    // 也不改变上面任何一个按值 `String` 方法的签名。先加视图变体而不是静默
    // 迁移，是为了让现有调用点在编译期不受影响；需要零拷贝时改用视图版本，
    // 需要新块时继续用 `String` 版本。字面量没有隐式转换，写 `"abc".view()`。

    /// 从接收者取得只读视图：不复制字节、不转移所有权（见 `StringView`）。
    pub fn view(&self) -> StringView {
        return view_of(self)
    }

    /// `order` 的视图入参版本：两个操作数都只读，都不必是 `String`。
    pub fn order_view(&self, other: StringView) -> Int {
        return view_order_text(view_of(self), other)
    }

    /// `starts_with` 的视图入参版本。
    pub fn starts_with_view(&self, prefix: StringView) -> Bool {
        return view_starts_with_text(view_of(self), prefix)
    }

    /// `ends_with` 的视图入参版本。
    pub fn ends_with_view(&self, suffix: StringView) -> Bool {
        return view_ends_with_text(view_of(self), suffix)
    }

    /// `index_of` 的视图入参版本，未命中仍是 `Option.None`。
    pub fn index_of_view(&self, needle: StringView) -> Option[Int] {
        return view_offset_option(view_index_of_text(view_of(self), needle))
    }

    /// `last_index_of` 的视图入参版本，未命中仍是 `Option.None`。
    pub fn last_index_of_view(&self, needle: StringView) -> Option[Int] {
        return view_offset_option(view_last_index_of_text(view_of(self), needle))
    }

    /// `contains` 的视图入参版本。
    pub fn contains_view(&self, needle: StringView) -> Bool {
        return view_contains_text(view_of(self), needle)
    }
}
