fn mix(left: Int, right: Int) -> Int {
    return (left & right) | (left ^ right)
}

fn shifts(value: Int, amount: Int) -> Int {
    return (value << amount) >> 1
}

fn main() -> Int {
    let anded = 12 & 10
    let ored = 12 | 10
    let xored = 12 ^ 10
    let shifted = (1 << 6) >> 2
    let negated = ~7
    let total = mix(anded, ored) + xored + shifts(shifted, 3) + negated
    return total - 45
}