fn narrow(value: Int) -> U8 {
    return value as U8
}

fn widen(value: U8) -> Int {
    return value as Int
}

fn main() -> Int {
    let small: U8 = 200
    let limit: U8 = 44
    let clipped = narrow(300)
    let widened = widen(small)
    let wider: U16 = small as U16
    let back = wider as U8
    let signed: I32 = -5
    let total = widened + clipped as Int + signed as Int
    if back > limit {
        return 1
    }
    return total - 255
}
