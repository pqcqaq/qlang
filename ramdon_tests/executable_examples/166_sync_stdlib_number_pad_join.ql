// Regression for the number formatting / padding / join slice added to
// `std.strconv` and `std.string`: integer -> decimal or hex digits, byte-wise
// `pad_left` / `pad_right`, and `join(parts, separator)` folding several
// `String` views into one fresh caller-owned block.
//
// A standalone `ramdon_tests` program has no package manifest, and
// `ql build <file>` rejects `imported value lowering` for a bare single file, so
// `use std.strconv.format_u64` / `use std.string.String.{pad_left}` cannot be
// used here. The layout and the byte-level helpers are inlined verbatim from
// `stdlib/packages/strconv/src/lib.ql` and `stdlib/packages/string/src/lib.ql`,
// exactly like example 118 does for the `StringView` surface. What this example
// still pins down end to end is the contract: the spelling of every edge value,
// the byte width and fill side of padding, where `join` puts its separators, and
// that every result is a fresh caller-owned block.
//
// Exit codes: 42 on success, one distinct code per failed assertion.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn memcpy(target: *mut U8, source: *const U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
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

fn put_byte(block: *mut U8, index: Int, byte: Int) {
    let cursor: *mut U8 = unsafe { block + index }
    unsafe { *cursor = byte as U8; }
}

fn copy_range(target: *mut U8, offset: Int, source: String, start: Int, bytes: Int) {
    if bytes > 0 {
        let destination: *mut U8 = unsafe { target + offset }
        let origin: *const U8 = unsafe { address_of(source) + start }
        memcpy(destination, origin, bytes)
    }
}

fn byte_of(text: String, index: Int) -> Int {
    let cursor: *const U8 = unsafe { address_of(text) + index }
    let loaded: U8 = unsafe { *cursor }
    return loaded as Int
}

fn free_text(text: String) {
    let block: *mut U8 = unsafe { address_of(text) as *mut U8 }
    free(block)
}

// --- std.strconv: 符号 + 数值数字，块归调用者所有 ---------------------------

fn normalized_radix(radix: Int) -> Int {
    if radix < 2 {
        return 10
    }
    if radix > 36 {
        return 10
    }
    return radix
}

/// `-2^63` 的绝对值是 `2^63`，所以数字一律在 `U64` 里数。
fn magnitude(value: Int) -> U64 {
    if value < 0 {
        let narrowed: U64 = value as U64
        return 0 as U64 - narrowed
    }
    return value as U64
}

fn digit_count(value: U64, radix: U64) -> Int {
    var count = 1
    var remaining = value
    while remaining >= radix {
        remaining = remaining / radix
        count = count + 1
    }
    return count
}

fn digit_byte(digit: Int) -> Int {
    if digit < 10 {
        return 48 + digit
    }
    return 87 + digit
}

fn format_unsigned_radix(value: U64, radix: Int) -> String {
    let base = normalized_radix(radix)
    let wide_radix: U64 = base as U64
    let digits = digit_count(value, wide_radix)
    let block = reserve(digits)
    var cursor = digits
    var remaining = value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % wide_radix
        remaining = remaining / wide_radix
        cursor = cursor - 1
        put_byte(block, cursor, digit_byte(digit as Int))
    }
    if cursor == digits {
        cursor = digits - 1
        put_byte(block, cursor, 48)
    }
    return build(block, digits)
}

fn format_unsigned(value: U64) -> String {
    return format_unsigned_radix(value, 10)
}

fn format_signed_radix(value: Int, radix: Int) -> String {
    let base = normalized_radix(radix)
    let wide_radix: U64 = base as U64
    let wide_value = magnitude(value)
    let digits = digit_count(wide_value, wide_radix)
    var width = digits
    if value < 0 {
        width = width + 1
    }
    let block = reserve(width)
    var cursor = width
    var remaining = wide_value
    while remaining > 0 as U64 {
        let digit: U64 = remaining % wide_radix
        remaining = remaining / wide_radix
        cursor = cursor - 1
        put_byte(block, cursor, digit_byte(digit as Int))
    }
    if cursor == width {
        cursor = width - 1
        put_byte(block, cursor, 48)
    }
    if value < 0 {
        cursor = cursor - 1
        put_byte(block, cursor, 45)
    }
    return build(block, width)
}

fn format_signed(value: Int) -> String {
    return format_signed_radix(value, 10)
}

fn format_hex(value: Int) -> String {
    return format_signed_radix(value, 16)
}

// --- std.string: 按字节补边，结果总是新块 ----------------------------------

fn pad_text(text: String, width: Int, fill: Int, left: Bool) -> String {
    let length = width_of(text)
    var total = width
    if total < length {
        total = length
    }
    let block = reserve(total)
    let padding = total - length
    var text_offset = 0
    if left {
        text_offset = padding
    }
    copy_range(block, text_offset, text, 0, length)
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

extend String {
    pub fn pad_left(self, width: Int, fill: Int) -> String {
        return pad_text(self, width, fill, true)
    }

    pub fn pad_right(self, width: Int, fill: Int) -> String {
        return pad_text(self, width, fill, false)
    }
}

// --- std.string: join 把若干视图拼进一个新块 --------------------------------

fn join[N](values: [String; N], separator: String) -> String {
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
        let slot: *const String = unsafe { &values[index] }
        let value: String = unsafe { *slot }
        total = total + width_of(value)
        index = index + 1
    }
    let block = reserve(total)
    var position = 0
    index = 0
    while index < count {
        if index > 0 {
            copy_range(block, position, separator, 0, separator_width)
            position = position + separator_width
        }
        let slot: *const String = unsafe { &values[index] }
        let value: String = unsafe { *slot }
        let width = width_of(value)
        copy_range(block, position, value, 0, width)
        position = position + width
        index = index + 1
    }
    return build(block, total)
}

// --- 断言用的小工具（不是被测 API） -----------------------------------------

fn same_text(left: String, right: String) -> Bool {
    let left_width = width_of(left)
    if left_width != width_of(right) {
        return false
    }
    var index = 0
    while index < left_width {
        if byte_of(left, index) != byte_of(right, index) {
            return false
        }
        index = index + 1
    }
    return true
}

fn main() -> Int {
    // 整数表：0 / 负数 / 各边界值都必须十进制拼写正确
    let zero = format_signed(0)
    if !same_text(zero, "0") {
        return 1
    }
    let negative = format_signed(0 - 12345)
    if !same_text(negative, "-12345") {
        return 2
    }
    let maximum = format_signed(9223372036854775807)
    if !same_text(maximum, "9223372036854775807") {
        return 3
    }
    let minimum = format_signed(0 - 9223372036854775807 - 1)
    if !same_text(minimum, "-9223372036854775808") {
        return 4
    }
    if width_of(minimum) != 20 {
        return 5
    }

    // 十六进制走同一条符号 + 数值路径
    let minimum_hex = format_hex(0 - 9223372036854775807 - 1)
    if !same_text(minimum_hex, "-8000000000000000") {
        return 6
    }
    let hex = format_hex(255)
    if !same_text(hex, "ff") {
        return 7
    }
    let negative_hex = format_hex(0 - 255)
    if !same_text(negative_hex, "-ff") {
        return 8
    }

    // U64 没有符号：`2^64 - 1` 和 `2^63` 都要打满
    let unsigned_maximum = format_unsigned(0 as U64 - 1 as U64)
    if !same_text(unsigned_maximum, "18446744073709551615") {
        return 9
    }
    let two_to_sixty_three = format_unsigned(9223372036854775807 as U64 + 1 as U64)
    if !same_text(two_to_sixty_three, "9223372036854775808") {
        return 10
    }
    let unsigned_hex = format_unsigned_radix(0 as U64 - 1 as U64, 16)
    if !same_text(unsigned_hex, "ffffffffffffffff") {
        return 11
    }
    let zero_binary = format_unsigned_radix(0 as U64, 2)
    if !same_text(zero_binary, "0") {
        return 12
    }

    // 2..=36 之外按十进制；36 进制用小写字母
    let base_thirty_six = format_unsigned_radix(35 as U64, 36)
    if !same_text(base_thirty_six, "z") {
        return 13
    }
    let base_one = format_signed_radix(12345, 1)
    if !same_text(base_one, "12345") {
        return 14
    }

    // 左补 / 右补：宽度按字节算，填充字节由调用者给
    let left = "42".pad_left(5, 32)
    if !same_text(left, "   42") {
        return 15
    }
    if width_of(left) != 5 {
        return 16
    }
    let right = "42".pad_right(5, 32)
    if !same_text(right, "42   ") {
        return 17
    }
    let zeros = "42".pad_left(5, 48)
    if !same_text(zeros, "00042") {
        return 18
    }
    if byte_of(zeros, 0) != 48 {
        return 19
    }

    // 宽度小于等于长度时原样复制（不截断），负宽度也不截断
    let narrow = "abcdef".pad_left(3, 46)
    if !same_text(narrow, "abcdef") {
        return 20
    }
    let negative_width = "echo".pad_right(0 - 2, 32)
    if !same_text(negative_width, "echo") {
        return 21
    }

    // 空串补边：填满整个请求宽度
    let dashes = "".pad_left(3, 45)
    if !same_text(dashes, "---") {
        return 22
    }
    let empty = "".pad_right(0, 32)
    if width_of(empty) != 0 {
        return 23
    }

    // 补出来的块归调用者：和源字面量不是同一块内存
    let source = " 7 "
    let padded = source.pad_left(6, 46)
    if !same_text(padded, "... 7 ") {
        return 24
    }
    if address_of(padded) == address_of(source) {
        return 25
    }
    if address_of(padded) == none {
        return 26
    }

    // join：分隔符只在相邻两段之间，结果长度 = 各段 + (段数 - 1) * 分隔符
    let parts: [String; 3] = ["a", "bb", "ccc"]
    let joined = join(parts, "-")
    if !same_text(joined, "a-bb-ccc") {
        return 27
    }
    if width_of(joined) != 8 {
        return 28
    }
    let glued = join(parts, "")
    if !same_text(glued, "abbccc") {
        return 29
    }
    let single: [String; 1] = ["only"]
    if !same_text(join(single, "-"), "only") {
        return 30
    }
    let none_parts: [String; 0] = []
    if width_of(join(none_parts, "-")) != 0 {
        return 31
    }
    let holed: [String; 3] = ["", "x", ""]
    if !same_text(join(holed, "--"), "--x--") {
        return 32
    }
    if address_of(joined) == address_of(parts[0]) {
        return 33
    }
    if address_of(joined) == none {
        return 34
    }

    // 所有块都由调用者释放，std.io.free_string 走的就是这里
    free_text(zero)
    free_text(negative)
    free_text(maximum)
    free_text(minimum)
    free_text(minimum_hex)
    free_text(hex)
    free_text(negative_hex)
    free_text(unsigned_maximum)
    free_text(two_to_sixty_three)
    free_text(unsigned_hex)
    free_text(zero_binary)
    free_text(base_thirty_six)
    free_text(base_one)
    free_text(left)
    free_text(right)
    free_text(zeros)
    free_text(narrow)
    free_text(negative_width)
    free_text(dashes)
    free_text(empty)
    free_text(padded)
    free_text(joined)
    free_text(glued)
    free_text(join(single, "-"))
    free_text(join(none_parts, "-"))
    free_text(join(holed, "--"))

    return 42
}
