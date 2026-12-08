struct Pair {
    x: Int,
}

extend Pair {
    fn op_add(self, other: Pair) -> Bool {
        return true
    }
}

fn plus_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    let a: Pair = Pair { x: 1 }
    let b: Pair = Pair { x: 2 }
    let total: Int = plus_one(a + b)
    return total
}
