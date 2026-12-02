package std.result

use std.option.Option as Option

pub enum Result[T, E] {
    Ok(T),
    Err(E),
}

// The declaration is private here: `std.option` already exports `exit` to a
// consuming package, and two direct dependencies exporting one symbol are
// rejected. A consumer that calls `unwrap_ok` or `expect_ok` declares the
// same host function itself (see `tests/smoke.ql`).
extern "c" fn exit(code: Int) -> Never

// `halt` keeps the type checker satisfied on the branch where `unwrap_ok` and
// `expect_ok` must not return: it exits the process, and its `Never` return
// type says exactly that, so no branch back to a value is needed. The
// parameters stay so that a consumer's specialized copy of a generic caller can
// still name it (a bridge copy is type-checked where the caller lives).
fn halt[T, E](code: Int, value: Result[T, E]) -> Never {
    exit(code);
}

pub fn is_ok[T, E](value: Result[T, E]) -> Bool {
    return match value {
        Result.Ok(_) => true,
        Result.Err(_) => false,
    }
}

pub fn is_err[T, E](value: Result[T, E]) -> Bool {
    return match value {
        Result.Ok(_) => false,
        Result.Err(_) => true,
    }
}

pub fn unwrap_ok_or[T, E](value: Result[T, E], fallback: T) -> T {
    return match value {
        Result.Ok(inner) => inner,
        Result.Err(_) => fallback,
    }
}

pub fn unwrap_ok[T, E](value: Result[T, E]) -> T {
    return match value {
        Result.Ok(inner) => inner,
        Result.Err(_) => halt(1, value),
    }
}

pub fn expect_ok[T, E](value: Result[T, E], code: Int) -> T {
    return match value {
        Result.Ok(inner) => inner,
        Result.Err(_) => halt(code, value),
    }
}

// `map_ok` and `and_then_ok` pin the error type to `Int`: a bridge for a
// generic function carries one set of substitutions, and these two take the
// success side as their variable while every error stays a status code.
pub fn map_ok[T](value: Result[T, Int], transform: (T) -> T) -> Result[T, Int] {
    return match value {
        Result.Ok(inner) => Result.Ok(transform(inner)),
        Result.Err(error) => Result.Err(error),
    }
}

pub fn map_err[T, E](value: Result[T, E], transform: (E) -> E) -> Result[T, E] {
    return match value {
        Result.Ok(inner) => Result.Ok(inner),
        Result.Err(error) => Result.Err(transform(error)),
    }
}

pub fn and_then_ok[T](value: Result[T, Int], transform: (T) -> Result[T, Int]) -> Result[T, Int] {
    return match value {
        Result.Ok(inner) => transform(inner),
        Result.Err(error) => Result.Err(error),
    }
}

pub fn or_ok[T, E](value: Result[T, E], fallback: Result[T, E]) -> Result[T, E] {
    return match value {
        Result.Ok(inner) => Result.Ok(inner),
        Result.Err(_) => fallback,
    }
}

pub fn ok_or[T, E](value: Option[T], error: E) -> Result[T, E] {
    return match value {
        Option.Some(inner) => Result.Ok(inner),
        Option.None => Result.Err(error),
    }
}

pub fn to_option[T, E](value: Result[T, E]) -> Option[T] {
    return match value {
        Result.Ok(inner) => Option.Some(inner),
        Result.Err(_) => Option.None,
    }
}

pub fn error_to_option[T, E](value: Result[T, E]) -> Option[E] {
    return match value {
        Result.Ok(_) => Option.None,
        Result.Err(error) => Option.Some(error),
    }
}
