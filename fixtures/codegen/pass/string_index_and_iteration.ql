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
    let text = "ql"
    var total = first_byte(text)
    total = total + text[1]
    for byte in text {
        total = total - byte
    }
    total = total + sum_bytes("abc")
    return total
}
