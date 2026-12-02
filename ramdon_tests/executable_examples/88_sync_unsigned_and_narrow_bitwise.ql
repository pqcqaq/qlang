// Bitwise and shift operators accept every integer type, not only `Int`. The
// result keeps the operand's own type, so a `UInt` shift stays unsigned and
// `>>` shifts zeroes in where a signed shift copies the sign bit; `~` keeps the
// operand's width as well.
fn mix_unsigned(value: UInt) -> UInt {
    let cleared: UInt = value & (0x0F as UInt)
    let spread: UInt = cleared << 2
    let folded: UInt = spread | (value >> 4)
    return folded ^ (0x33 as UInt)
}

fn mix_wide(value: U64) -> U64 {
    let lowered: U64 = value >> 1
    let raised: U64 = lowered << 1
    return raised & (0xFF as U64)
}

fn mix_narrow(value: U8) -> U8 {
    let flipped: U8 = ~value
    let low: U8 = flipped & (0x0F as U8)
    let halved: U8 = value >> 1
    return low | halved
}

fn mix_signed(value: Int) -> Int {
    // A signed `>>` copies the sign bit in, so this is arithmetic halving
    // followed by a shift back out rather than a logical shift.
    let halved: Int = value >> 1
    let restored: Int = halved << 1
    return restored ^ value
}

fn main() -> Int {
    // The narrow values below are cast from wider ones on purpose: a narrow
    // binding initialised straight from a constant expression is lowered with an
    // `i64` store (a pre-existing backend defect unrelated to bitwise
    // widths), and this example is about the operators.
    let unsigned_seed: Int = 243
    let unsigned_value: UInt = unsigned_seed as UInt
    let unsigned_result: UInt = mix_unsigned(unsigned_value)

    let wide_seed: Int = 255
    let wide_value: U64 = wide_seed as U64
    let wide_result: U64 = mix_wide(wide_value)
    let wide_halved: U64 = wide_value >> 1

    let narrow_seed: Int = 240
    let narrow_value: U8 = narrow_seed as U8
    let narrow_result: U8 = mix_narrow(narrow_value)

    let signed_value: Int = 0 - 9
    let signed_result: Int = mix_signed(signed_value)

    // 0xF3 cleared to its low nibble is 3, shifted left twice is 12; the
    // high nibble is 15, so the fold is 12 | 15 == 15 and xor 0x33 == 0x3C.
    if unsigned_result != (0x3C as UInt) {
        return 3
    }
    // 0x00FF >> 1 == 0x7F, << 1 == 0xFE, & 0xFF == 0xFE.
    if wide_result != (0xFE as U64) || wide_halved != (0x7F as U64) {
        return 4
    }
    // ~0xF0 == 0x0F, & 0x0F == 0x0F; 0xF0 >> 1 == 0x78, so the union
    // is 0x7F.
    if narrow_result != (0x7F as U8) {
        return 5
    }
    // -9 >> 1 == -5 and -5 << 1 == -10, so `restored ^ value` is 1.
    if signed_result != 1 {
        return 6
    }
    return 42
}
