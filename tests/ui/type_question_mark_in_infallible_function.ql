enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

fn helper() -> Outcome[Int, Int] {
    return Outcome.Ok(1)
}

fn run() -> Int {
    let value: Int = helper()?
    return value
}

fn main() -> Int {
    return 0
}
