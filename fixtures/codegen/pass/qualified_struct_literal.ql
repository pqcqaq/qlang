use qual.S as S

struct S {
    slot: Int,
}

fn main() -> Int {
    let plain: S = S { slot: 1 }
    let qualified = qual.S { slot: plain.slot + 1 }
    return qualified.slot
}