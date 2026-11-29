const MASK: Int = 0b1010_1100 & 0xFF

fn fold(seed: Int) -> Int {
    let mixed = (seed & 0xF0) | (seed ^ 0x0F)
    let spread = (1 << 6) >> 3
    return (mixed ^ spread) & ~1
}

fn main() -> Int {
    let base = MASK
    let shifted = (base << 1) >> 2
    let negated = ~shifted & 0xFF
    let combined = fold(base) + fold(negated)
    return combined & 0x3F
}