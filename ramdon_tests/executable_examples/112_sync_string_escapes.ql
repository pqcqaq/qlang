// String escapes are decoded by the lexer, so a literal is stored as the
// bytes it denotes rather than the bytes that spell it in the source.
//
// `"a\nb"` is three bytes — 0x61, 0x0A, 0x62 — not four (`a`, backslash, `n`,
// `b`). Both the runtime length used by `for byte in text` and the bounds
// check used by `text[index]` therefore see 3, and `text[1]` is the line feed.
//
// Sum of the three bytes is 97 + 10 + 98 = 205; adding `text[1]` (10) again
// gives the exit code 215. If the escape were still literal, the bytes would
// be 97, 92, 110, 98 (sum 397, four iterations, `text[1]` = 92) and the
// program would not return 215.
fn main() -> Int {
    let text: String = "a\nb"
    var total: Int = 0
    for byte in text {
        total = total + byte
    }
    return total + text[1]
}
