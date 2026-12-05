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
        Result.Err(_) => exit(1),
    }
}

pub fn expect_ok[T, E](value: Result[T, E], code: Int) -> T {
    return match value {
        Result.Ok(inner) => inner,
        Result.Err(_) => exit(code),
    }
}

// `map_ok` and `and_then_ok` carry the success value across a type change
// (`T` in, `U` out) but pin the error type to `Int`: every error these
// two see is a status code, and pinning it keeps both substitutions of the
// bridge to the success side and the error side it always has.
pub fn map_ok[T, U](value: Result[T, Int], transform: (T) -> U) -> Result[U, Int] {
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

pub fn and_then_ok[T, U](value: Result[T, Int], transform: (T) -> Result[U, Int]) -> Result[U, Int] {
    return match value {
        Result.Ok(inner) => transform(inner),
        Result.Err(error) => Result.Err(error),
    }
}

// 保留：这是 stdlib 的公开 API，审计里没有仓内调用只说明当前示例用不到；删除会破坏已发布的接口契约。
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
