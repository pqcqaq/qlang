// `Result[Void, E]`: an enum variant whose payload is `Void`.
//
// `Void` and the unit value `()` are the same value, so `Ok(())` is a valid
// `Ok` payload for a `Void` payload field even though `()` and `Void` are
// spelled differently -- the argument check for an enum variant payload treats
// them as interchangeable (nothing else does: a `Void` local, parameter or
// struct field is still rejected, because `void` is not a storable LLVM type).
//
// The backend lowers such a payload as a zero-sized field, spelled `{}` and
// given no bytes: the enum value stays tag-only, so `Result[Void, Int]` has
// the same size and alignment as `Result[(), Int]`. The `Ok(())` payload store
// is elided entirely, and the `Ok` arm's binding is slot-less.
//
// main: ok() is `Ok(())`, so its code is 41; fail() is `Err(7)`, so its
// code is 7. 41 + 7 = 48, and 48 - 6 = 42.
enum Result[V, E] {
    Ok(V),
    Err(E),
}

fn ok() -> Result[Void, Int] {
    return Result.Ok(())
}

fn fail() -> Result[Void, Int] {
    return Result.Err(7)
}

fn code_of(value: Result[Void, Int]) -> Int {
    return match value {
        Result.Ok(unit) => 41,
        Result.Err(reason) => reason,
    }
}

fn main() -> Int {
    let first: Result[Void, Int] = ok()
    let second: Result[Void, Int] = fail()
    let first_code: Int = code_of(first)
    let second_code: Int = code_of(second)
    if first_code != 41 {
        return 1
    }
    if second_code != 7 {
        return 2
    }
    return first_code + second_code - 6
}
