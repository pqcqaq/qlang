struct Pair {
    lo: Int,
    hi: Int,
}

struct Wrap {
    f: (Int) -> Int,
}

fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn make_adder(base: Int) -> (Int) -> Int {
    let p = Pair { lo: base, hi: 1 }
    return (x: Int) => x + p.lo
}

fn main() -> Int {
    let p = Pair { lo: 40, hi: 2 }
    let via_apply = apply((x: Int) => x + p.hi, 40)
    if via_apply != 42 {
        return 1
    }
    let w = Wrap { f: (x: Int) => x + p.lo }
    if w.f(2) != 42 {
        return 2
    }
    let adder = make_adder(38)
    if adder(4) != 42 {
        return 3
    }
    return 42
}
