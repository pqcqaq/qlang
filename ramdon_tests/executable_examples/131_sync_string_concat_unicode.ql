// `String + String` 的 UTF-8 与空串回归（M4.1）。
//
// `String` 的长度是**字节**长度，`+` 只搬字节、不做任何编码解码；所以多字节
// 字符必须原样拼起来，空串两侧都必须只是长度上的加法。`String.concat` 在
// stdlib 里就是 `width_of` + `memcpy`，这里逐条对照同一形状，并手工释放结果
// 以证明 `+` 的结果是一块独立的 `malloc` 块。
//
// A standalone `ramdon_tests` program has no package manifest, so the ABI
// helpers are inlined here instead of imported from `std.string`.
//
// Exit codes: 42 on success, one distinct code per failed assertion.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

fn address_of(text: String) -> *mut U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let loaded: *const U8 = unsafe { *view }
    return loaded as *mut U8
}

fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

fn byte_at(text: String, index: Int) -> Int {
    let base: *const U8 = address_of(text) as *const U8
    let cursor: *const U8 = unsafe { base + index }
    let loaded: U8 = unsafe { *cursor }
    return loaded as Int
}

fn is_null(block: *mut U8) -> Bool {
    let empty: *mut U8 = none
    return block == empty
}

fn join_labels(left: String, right: String) -> String {
    return left + right
}

fn main() -> Int {
    // 1. Every side of a concatenation is measured in bytes: 中 = 3 bytes,
    //    文 = 3 bytes, 🙂 = 4 bytes, x = 1 byte.
    let chinese: String = "中" + "文"
    if chinese != "中文" {
        return 1
    }
    if width_of(chinese) != 6 {
        return 2
    }
    if byte_at(chinese, 0) != 0xE4 {
        return 3
    }
    if byte_at(chinese, 5) != 0x87 {
        return 4
    }

    let emoji: String = "🙂" + "x"
    if emoji != "🙂x" {
        return 5
    }
    if width_of(emoji) != 5 {
        return 6
    }
    if byte_at(emoji, 4) != 0x78 {
        return 7
    }

    // 2. Multi-byte operands through parameters and variables, still pure bytes.
    let left = "🙂"
    let right = "中"
    let pair: String = left + right
    if pair != "🙂中" {
        return 8
    }
    if width_of(pair) != 7 {
        return 9
    }
    let from_params: String = join_labels(left, right)
    if from_params != pair {
        return 10
    }

    // 3. Empty sides are length arithmetic, not special cases: the empty result
    //    still owns a non-null one-byte block (`malloc(1)` in `String.concat`).
    let empty = ""
    let unicode_left: String = empty + "中文"
    if unicode_left != "中文" {
        return 11
    }
    let unicode_right: String = "中文" + empty
    if unicode_right != "中文" {
        return 12
    }
    let both_empty: String = empty + empty
    if width_of(both_empty) != 0 {
        return 13
    }
    if is_null(address_of(both_empty)) {
        return 14
    }

    // 4. Each result is its own block; releasing it leaves the operands alone.
    let chinese_block: *mut U8 = address_of(chinese)
    if chinese_block == address_of(left) {
        return 15
    }
    if chinese_block == address_of(right) {
        return 16
    }
    free(address_of(from_params))
    if left != "🙂" {
        return 17
    }
    if right != "中" {
        return 18
    }

    // 5. Release every fresh block; a wrong pointer would corrupt the heap here.
    free(chinese_block)
    free(address_of(emoji))
    free(address_of(pair))
    free(address_of(unicode_left))
    free(address_of(unicode_right))
    free(address_of(both_empty))

    return 42
}
