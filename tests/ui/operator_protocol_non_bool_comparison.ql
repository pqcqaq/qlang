struct Pair {
    x: Int,
}

extend Pair {
    fn op_lt(&self, other: Pair) -> Int {
        return self.x
    }
}

fn ordered(a: Pair, b: Pair) -> Bool {
    return a < b
}

fn main() -> Int {
    let a: Pair = Pair { x: 1 }
    let b: Pair = Pair { x: 2 }
    ordered(a, b);
    return 0
}
