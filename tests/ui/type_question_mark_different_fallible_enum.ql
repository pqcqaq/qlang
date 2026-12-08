enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

enum Maybe[T] {
    Some(T),
    None,
}

fn helper() -> Outcome[Int, Int] {
    return Outcome.Ok(1)
}

fn run() -> Maybe[Int] {
    let value: Int = helper()?
    return Maybe.Some(value)
}

fn main() -> Int {
    return 0
}
