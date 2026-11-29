fn classify(value: Int) -> Int {
    return match value {
        0xFF => { 255 }
        0b1010 => { 10 }
        0o17 => { 15 }
        1_000 => { 1000 }
        _ => { 0 }
    }
}

fn main() -> Int {
    let digits = classify(255) + classify(10) + classify(15) + classify(1000)
    return digits - 1238
}
