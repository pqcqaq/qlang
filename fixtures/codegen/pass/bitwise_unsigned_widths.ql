// The right-shift opcode follows the operand's signedness, and every operator
// keeps the operand's own type instead of widening to `Int`.
fn shift_unsigned(value: UInt, amount: UInt) -> UInt {
    return (value >> amount) | (value << 1)
}

fn shift_signed(value: Int, amount: Int) -> Int {
    return (value >> amount) & ~3
}

fn main() -> Int {
    let unsigned_value: UInt = 252 as UInt
    let signed_value: Int = 0 - 4
    let unsigned_result: UInt = shift_unsigned(unsigned_value, 1 as UInt)
    let signed_result: Int = shift_signed(signed_value, 1)
    // 252 >> 1 == 126; 126 | (252 << 1 == 504) == 510.
    if unsigned_result != (510 as UInt) {
        return 1
    }
    // -4 >> 1 == -2; ~3 == -4, so the mask clears the low two bits: -4.
    if signed_result != (0 - 4) {
        return 2
    }
    return 42
}
