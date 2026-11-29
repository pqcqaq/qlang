fn narrow(value: Int) -> U8 {
    return value as U8
}

fn widen(value: U8) -> Int {
    return value as Int
}

fn main() -> Int {
    let small: U8 = 200
    let limit: U8 = 44
    let zero: I8 = 0
    let size: USize = 8
    let offset: I32 = -5
    let clipped = narrow(300)
    let widened = widen(small)
    let signed = offset as Int
    let wider: U16 = small as U16
    let back = wider as U8
    let negative = small as I8
    let unsigned_above = back > limit
    let bounded = clipped <= limit
    let wraps_negative = negative < zero
    let total = widened + clipped as Int + signed + size as Int
    if unsigned_above && bounded && wraps_negative {
        return total - 240
    }
    return 1
}