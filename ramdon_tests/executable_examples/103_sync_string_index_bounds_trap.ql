// A `String` byte index is bounds-checked at run time, like a fixed-array
// index. `s[i]` reads one byte in `0..=255`, and the length is a runtime
// value, so the compiler emits a check against the length that was loaded from
// the value: an index past the end aborts through `llvm.trap` (`ud2`, so the
// process dies with the illegal-instruction exception) instead of reading
// memory outside the buffer.
//
// `"abc"` is 97, 98, 99 and its length is 3, so `text[3]` is one past the end
// and traps. The index is a runtime binding so the checked path is the same one
// a caller-computed index takes.
fn main() -> Int {
    let text: String = "abc"
    let index: Int = 3
    return text[index]
}
