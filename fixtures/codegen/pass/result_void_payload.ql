// An enum variant whose payload is `Void`, so `Result[Void, E]` exists.
//
// A `Void` payload carries no value, so it is a zero-sized payload: the
// variant's payload field is spelled as the empty struct `{}` (not as `void`,
// which is not a storable type) and the payload storage the tag sits next to is
// the zero-sized `[0 x i8]`. The enum value itself stays tag-only in layout:
// its size and alignment are the same as for an enum with no payload at all.
//
// `Ok(())` is accepted here because the unit value `()` *is* the `Void` value,
// so the payload store is elided and only the tag is written. `Err(7)` writes
// its `i64` payload as any other payload-bearing variant does.
//
// `main` matches on both variants: the `Ok` arm binds the zero-sized payload
// (a slot-less local), the `Err` arm binds the `i64` payload.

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

fn main() -> Int {
    let first: Result[Void, Int] = ok()
    let second: Result[Void, Int] = fail()
    let first_code: Int = match first {
        Result.Ok(unit) => 41,
        Result.Err(reason) => reason,
    }
    let second_code: Int = match second {
        Result.Ok(unit) => 41,
        Result.Err(reason) => reason,
    }
    if first_code != 41 {
        return 2
    }
    if second_code != 7 {
        return 3
    }
    return 42
}
