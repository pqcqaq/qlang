// `?` on a `Result` the module does not declare itself. The dependency bridge
// copies a dependency's public enum into the consuming module as
// `pub extern enum Result[T, E] { Ok(T), Err(E) }`, and this file is exactly
// that shape: the operator has to plan the propagation from the declaration the
// bridge injected, not from the module's own item list.
//
// `half` fails on an odd value, so `run`'s single `?` behaves both ways:
// `run(8)` halves to 4 and returns `Ok(5)`, `run(7)` returns `Err(7)`
// unchanged and skips the rest of `run` (early return with the error it was
// given).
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
