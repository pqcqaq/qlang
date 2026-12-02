// A constant's declared type decides the width of its stored value: a cast in
// the initializer narrows the literal, so the store can never spill over the
// neighboring stack slot.
const HIGH_U8: U8 = 240 as U8
const NEGATIVE_I8: I8 = (0 - 5) as I8

fn read_u8() -> Int {
    let narrow: U8 = HIGH_U8
    let watched: Int = 7
    return watched + narrow as Int - 240
}

fn read_i8() -> Int {
    let narrow: I8 = NEGATIVE_I8
    let watched: Int = 7
    return watched + narrow as Int - (0 - 5)
}

fn main() -> Int {
    let first: Int = read_u8()
    if first != 7 {
        return 1
    }
    let second: Int = read_i8()
    if second != 7 {
        return 2
    }
    return 42
}
