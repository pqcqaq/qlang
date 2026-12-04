// `String` indexing and iteration.
//
// `s[i]` reads one byte of the string as an `Int` in `0..=255`: the index
// must be an `Int` (a non-`Int` index is a type error, a negative literal is
// a type error), there is no compile-time upper bound because the length is a
// runtime value, and reading past the end is a runtime bug rather than a
// diagnostic. `for byte in s` iterates the same bytes, left to right, and binds
// `byte: Int`; the iterable is a `String` place, a `String` literal, or a
// `const`/`static` `String`.
//
// main: `"abc"` is 97, 98, 99 -- so `first_byte` is 97, `text[2]` is 99,
// and the loop total is 97 + 98 + 99 = 294. `sum_bytes("xy")` covers the
// literal-rooted loop: 120 + 121 = 241. 294 - 252 = 42.
fn first_byte(text: String) -> Int {
    return text[0]
}

fn sum_bytes(text: String) -> Int {
    var total = 0
    for byte in text {
        total = total + byte
    }
    return total
}

fn main() -> Int {
    let text = "abc"
    if first_byte(text) != 97 {
        return 1
    }
    if text[2] != 99 {
        return 2
    }
    let total = sum_bytes(text)
    if total != 294 {
        return 3
    }
    let literal_total = sum_bytes("xy")
    if literal_total != 241 {
        return 4
    }
    return total - 252
}
