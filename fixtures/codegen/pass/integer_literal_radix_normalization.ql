fn classify(value: Int) -> Int {
    return match value {
        0xFF => { 255 }
        0b1010 => { 10 }
        _ => { 0 }
    }
}

fn main() -> Int {
    return classify(255) - 255
}
