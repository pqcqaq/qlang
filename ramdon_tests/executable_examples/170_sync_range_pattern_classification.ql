// Range patterns are half-open `[start, end)`: `0..10` matches 0 through 9.
// HIR lowers the range to a binding plus a comparison guard, so codegen only
// sees the existing guard path. `a..` and `..b` leave one side unbounded.
fn bucket(value: Int) -> Int {
    return match value {
        0..10 => 1,
        10..20 => 2,
        20.. => 3,
        _ => 0,
    }
}

fn main() -> Int {
    if bucket(0) != 1 {
        return 1
    }
    if bucket(9) != 1 {
        return 2
    }
    if bucket(10) != 2 {
        return 3
    }
    if bucket(19) != 2 {
        return 4
    }
    if bucket(20) != 3 {
        return 5
    }
    if bucket(0 - 1) != 0 {
        return 6
    }
    return 42
}