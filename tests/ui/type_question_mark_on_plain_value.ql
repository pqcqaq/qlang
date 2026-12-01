enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

fn helper() -> Int {
    return 1
}

fn main() -> Int {
    let value: Int = helper()?
    return value
}