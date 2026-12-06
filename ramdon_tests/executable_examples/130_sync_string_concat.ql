// `String + String` (M4.1) 的端到端回归。
//
// A standalone `ramdon_tests` program has no package manifest, so `std.string`
// helpers cannot be imported here; the `String` ABI (`{ ptr, i64 }`) is read
// through the value's own address exactly like `stdlib/packages/string` does.
//
// What this pins:
//   1. literal + literal, variable + variable and chained additions all produce
//      the right bytes and the right (byte) length;
//   2. the result is a *fresh* `malloc` block -- its data pointer differs from
//      both inputs, so releasing it cannot release a literal;
//   3. the inputs stay readable after the concatenation (the operation copies,
//      it does not consume the bytes of its operands);
//   4. an empty side and a two-empty-sides concatenation behave like
//      `String.concat`: length 0, non-null data pointer (`malloc(1)`), and the
//      result can be released normally;
//   5. `+` still feeds `==` / `!=` directly.
//
// Exit codes: 42 on success, one distinct code per failed assertion.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

/// The `{ ptr, i64 }` cell, read through the value's own address.
fn address_of(text: String) -> *mut U8 {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let loaded: *const U8 = unsafe { *view }
    return loaded as *mut U8
}

/// The byte length, read through the value's own address.
fn width_of(text: String) -> Int {
    let view: *const *const U8 = unsafe { (&text) as *const *const U8 }
    let length_slot: *const Int = unsafe { view as *const Int }
    let second: *const Int = unsafe { length_slot + 1 }
    return unsafe { *second }
}

fn is_null(block: *mut U8) -> Bool {
    let empty: *mut U8 = none
    return block == empty
}

fn join_labels(left: String, right: String) -> String {
    return left + right
}

fn main() -> Int {
    // 1. literal + literal and variable + variable agree, byte for byte.
    let a = "a"
    let b = "b"
    let literal_pair: String = "a" + "b"
    let variable_pair: String = a + b
    if literal_pair != variable_pair {
        return 1
    }
    if variable_pair != "ab" {
        return 2
    }
    if width_of(variable_pair) != 2 {
        return 3
    }
    let from_params: String = join_labels(a, b)
    if from_params != "ab" {
        return 4
    }

    // 2. Chained additions group left to right into one block per `+`.
    let chained: String = a + b + "c"
    if chained != "abc" {
        return 5
    }
    if width_of(chained) != 3 {
        return 6
    }

    // 3. The result owns a fresh block, different from both inputs.
    let result_block: *mut U8 = address_of(chained)
    if is_null(result_block) {
        return 7
    }
    if result_block == address_of(a) {
        return 8
    }
    if result_block == address_of(b) {
        return 9
    }

    // 4. The inputs are still readable: concatenation copies, it does not move.
    if a != "a" {
        return 10
    }
    if b != "b" {
        return 11
    }

    // 5. Empty sides: same block shape, length 0, non-null pointer, releasable.
    let empty = ""
    let left_empty: String = empty + a
    if left_empty != a {
        return 12
    }
    let right_empty: String = b + empty
    if right_empty != b {
        return 13
    }
    let both_empty: String = empty + empty
    if both_empty != empty {
        return 14
    }
    if width_of(both_empty) != 0 {
        return 15
    }
    if is_null(address_of(both_empty)) {
        return 16
    }
    free(address_of(both_empty))
    free(address_of(left_empty))
    free(address_of(right_empty))

    // 6. Release the fresh blocks; a wrong block would corrupt the heap here.
    free(result_block)
    free(address_of(variable_pair))
    free(address_of(literal_pair))
    free(address_of(from_params))

    // 7. `+` feeds `==` directly.
    let fed: Bool = (a + b) == "ab"
    if fed == false {
        return 17
    }

    return 42
}
