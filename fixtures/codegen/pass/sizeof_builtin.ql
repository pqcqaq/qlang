struct Pair {
    first: Int,
    second: U8,
}

fn main() -> Int {
    let a: Int = sizeof(Int)
    let b: Int = sizeof(U8)
    let c: Int = sizeof(Pair)
    let d: Int = sizeof(*mut Int)
    let e: Int = alignof(U16)
    let f: Int = alignof(Pair)
    let g: Int = sizeof(Pair) * 2
    return a + b + c + d + e + f + g
}
