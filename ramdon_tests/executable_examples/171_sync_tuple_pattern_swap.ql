// Tuple patterns destructure a tuple directly in a match arm and reuse the same
// `let` destructuring lowering, so `(left, right)` binds both elements.
fn describe(pair: (Int, Int)) -> Int {
    return match pair {
        (0, 0) => 0,
        (left, 0) => left,
        (0, right) => right,
        (left, right) => left * 10 + right,
    }
}

fn swap(pair: (Int, Int)) -> (Int, Int) {
    let (left, right) = pair
    return (right, left)
}

fn main() -> Int {
    if describe((0, 0)) != 0 {
        return 1
    }
    if describe((7, 0)) != 7 {
        return 2
    }
    if describe((0, 5)) != 5 {
        return 3
    }
    if describe((4, 2)) != 42 {
        return 4
    }
    let swapped = swap((1, 2))
    let (first, second) = swapped
    if first != 2 {
        return 5
    }
    if second != 1 {
        return 6
    }
    return 42
}