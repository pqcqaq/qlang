// A `Result` the module does not declare itself: the dependency bridge copies a
// dependency's public enum in as `pub extern enum`, and `?` must plan the
// propagation from that declaration alone. `half` fails on an odd value and
// `run`'s `?` returns that `Err` unchanged; `main` drives one success and one
// early return, so the IR must contain both `question` terminators.
pub extern enum Result[T, E] {
    Ok(T),
    Err(E),
}

fn half(value: Int) -> Result[Int, Int] {
    if value % 2 != 0 {
        return Result.Err(value)
    }
    return Result.Ok(value / 2)
}

fn run(value: Int) -> Result[Int, Int] {
    let halved: Int = half(value)?
    return Result.Ok(halved + 1)
}

fn main() -> Int {
    let ok: Result[Int, Int] = run(8)
    let ok_value: Int = match ok {
        Result.Ok(value) => value,
        Result.Err(code) => code,
    }
    if ok_value != 5 {
        return 2
    }
    let err: Result[Int, Int] = run(7)
    let err_value: Int = match err {
        Result.Err(code) => code,
        Result.Ok(value) => value,
    }
    if err_value != 7 {
        return 3
    }
    return 42
}