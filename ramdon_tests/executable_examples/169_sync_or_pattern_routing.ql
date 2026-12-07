// Or-patterns route one body from several alternatives: `1 | 2` is lowered to
// independent match arms tried in order, so either alternative reaches the body.
fn classify(value: Int) -> Int {
    return match value {
        1 | 2 => 10,
        3 => 20,
        4 | 5 | 6 => 30,
        _ => 0,
    }
}

fn main() -> Int {
    if classify(1) != 10 {
        return 1
    }
    if classify(2) != 10 {
        return 2
    }
    if classify(3) != 20 {
        return 3
    }
    if classify(5) != 30 {
        return 4
    }
    if classify(7) != 0 {
        return 5
    }
    return 42
}