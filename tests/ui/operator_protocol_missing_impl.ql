struct Pair {
    x: Int,
}

fn main() -> Int {
    let a: Pair = Pair { x: 1 }
    let b: Pair = Pair { x: 2 }
    let c: Pair = a + b
    return c.x
}