// A narrow constant's value keeps its declared width: an `i64` literal stored
// into an `i8`/`i16` slot would also overwrite the neighboring stack bytes,
// so the exit code proves the local after it survived.
const HIGH_U8: U8 = 240 as U8
const TWO_BYTES_U16: U16 = 40000 as U16

fn read_after_u8() -> Int {
    let narrow: U8 = HIGH_U8
    let watched: Int = 7
    return watched + narrow as Int - 240
}

fn read_after_u16() -> Int {
    let narrow: U16 = TWO_BYTES_U16
    let watched: Int = 7
    return watched + narrow as Int - 40000
}

fn read_before_u8() -> Int {
    let watched: Int = 7
    let narrow: U8 = HIGH_U8
    return watched + narrow as Int - 240
}

fn main() -> Int {
    let first: Int = read_after_u8()
    if first != 7 {
        return 1
    }
    let second: Int = read_after_u16()
    if second != 7 {
        return 2
    }
    let third: Int = read_before_u8()
    if third != 7 {
        return 3
    }
    return 42
}
