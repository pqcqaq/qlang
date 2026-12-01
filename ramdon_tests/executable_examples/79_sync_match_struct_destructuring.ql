// `match` on a struct: a struct pattern arm matches when every named field's
// sub-pattern matches, and the shorthand fields are bound for the arm body.
//
// `Point { x: 0, y }` tests only the literal `x` field and binds `y`;
// `Point { x: 1, y: 2 }` tests both fields and binds nothing. Lowering the
// second arm as a catch-all (the shape that worked before literal field tests)
// would take it for every non-zero `x` and return the wrong value.
//
// Nested patterns recurse: `Pair { a: Point { x: 3, y }, b: 4 }` extracts
// the inner `Point` before comparing `x`, and binds `y` from inside it. The
// `..` rest form leaves the remaining fields untested.
//
// Exit codes: 42 on success, other codes when a field test or binding is wrong.

struct Point {
    x: Int,
    y: Int,
}

struct Pair {
    a: Point,
    b: Int,
}

struct Flagged {
    flag: Bool,
    count: Int,
}

fn horizontal(point: Point) -> Int {
    return match point {
        Point { x: 0, y } => y,
        Point { x: 1, y: 2 } => 12,
        Point { .. } => 100,
    }
}

fn nested(pair: Pair) -> Int {
    return match pair {
        Pair { a: Point { x: 3, y }, b: 4 } => y,
        Pair { a: Point { y, .. }, b } if b == 1 => y + b,
        Pair { .. } => 1000,
    }
}

fn guarded(flagged: Flagged) -> Int {
    return match flagged {
        Flagged { flag: true, count } if count > 4 => count,
        Flagged { flag: false, count: 5 } => 5,
        Flagged { .. } => 100,
    }
}

fn main() -> Int {
    let origin = Point { x: 0, y: 7 }
    let unit = Point { x: 1, y: 2 }
    let other = Point { x: 5, y: 5 }

    let nested_hit = Pair { a: Point { x: 3, y: 9 }, b: 4 }
    let nested_bind = Pair { a: Point { x: 8, y: 6 }, b: 1 }
    let nested_miss = Pair { a: Point { x: 8, y: 6 }, b: 2 }

    let loud = Flagged { flag: true, count: 8 }
    let quiet = Flagged { flag: false, count: 5 }

    let first = horizontal(origin)
    let second = horizontal(unit)
    let third = horizontal(other)

    let hit = nested(nested_hit)
    let bind = nested(nested_bind)
    let miss = nested(nested_miss)

    let stop = guarded(loud)
    let silent = guarded(quiet)

    if first != 7 {
        return 71
    }
    if second != 12 {
        return 72
    }
    if third != 100 {
        return 73
    }
    if hit != 9 {
        return 74
    }
    if bind != 7 {
        return 75
    }
    if miss != 1000 {
        return 76
    }
    if stop != 8 {
        return 77
    }
    if silent != 5 {
        return 78
    }
    return 42
}
