// A `String` learns its length at run time, so every byte projection is
// bounds-checked against the length loaded from the value and traps past the
// end. This mirrors `array_index_bounds_check.ql`: a runtime index, an
// in-bounds constant index, and a `for` byte loop (whose header already tests
// the index against the length, so the body load stays unchecked).
fn pick(text: String, index: Int) -> Int {
    return text[index]
}

fn pick_first(text: String) -> Int {
    return text[0]
}

fn pick_tail(text: String) -> Int {
    return text[2]
}

fn sum_loop(text: String) -> Int {
    var total: Int = 0
    for byte in text {
        total = total + byte
    }
    return total
}

fn main() -> Int {
    let text: String = "ql"
    let index: Int = 1
    return pick(text, index) + pick_first(text) + pick_tail(text) + sum_loop("abc")
}
