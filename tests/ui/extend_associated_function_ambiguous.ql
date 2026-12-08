struct Pair {
    x: Int,
}

extend Pair {
    fn make() -> Pair {
        return Pair { x: 0 }
    }
}

extend Pair {
    fn make() -> Pair {
        return Pair { x: 1 }
    }
}

fn main() -> Int {
    let pair = Pair.make()
    return pair.x
}
