enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

fn load(v: Int) -> Outcome[Int, Int] {
    return Outcome.Ok(v)
}

fn run(value: Int) -> Outcome[Int, String] {
    let good: Int = load(value)?
    return Outcome.Ok(good)
}

fn main() -> Int {
    return 0
}