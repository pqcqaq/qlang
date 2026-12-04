// `String` iteration over a local binding in `main`.
//
// This is the shape that used to crash: a `for byte in text` whose iterable is
// a `let`-bound local of `main`'s body. The loop's length must be read after
// the binding is stored, which is why it is projected in the loop header instead
// of the function's entry block; reading it at entry loaded an uninitialized
// slot, so the loop ran a garbage number of times and the program died reading
// past the buffer.
//
// `"abc"` is 97, 98, 99: total is 294, and 294 - 252 = 42.
fn main() -> Int {
    let text = "abc"
    var total = 0
    for byte in text {
        total = total + byte
    }
    if total != 294 {
        return 1
    }
    return total - 252
}
