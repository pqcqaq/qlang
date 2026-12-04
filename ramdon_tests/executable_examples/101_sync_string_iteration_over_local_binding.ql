// `String` iteration over a local binding inside a called function.
//
// The sibling bug to `100_sync_string_iteration_in_main.ql`: here the iterable
// is a `let` binding of a non-`main` frame. It does not crash, which is the
// trap -- an entry-block length read of that slot yields 0, so the loop body
// never runs and the function silently returns a wrong answer. The length is now
// projected in the loop header, so the binding is already stored.
//
// `"abc"` is 97, 98, 99: total is 294, and 294 - 252 = 42. A loop that
// never ran would leave total at 0.
fn sum_local() -> Int {
    let text = "abc"
    var total = 0
    for byte in text {
        total = total + byte
    }
    return total
}

fn main() -> Int {
    let total = sum_local()
    if total != 294 {
        return 1
    }
    return total - 252
}
