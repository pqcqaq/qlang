fn sum_local() -> Int {
    let text = "abc"
    var total = 0
    for byte in text {
        total = total + byte
    }
    return total
}

fn main() -> Int {
    let text = "ab"
    var total = 0
    for byte in text {
        total = total + byte
    }
    return total + sum_local() - 447
}
