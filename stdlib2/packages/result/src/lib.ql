package std.result

// std.result —— 成功/失败（stdlib2 / M2）。
//
// 平台矩阵：纯 Qlang，零 extern，windows / linux / macos / bare 全部支持。
//
// 与旧 std.result 的 API 差异：**不导出 `unwrap_ok` / `expect_ok`**——和
// std.option 不导出 `unwrap`/`expect` 是同一个理由：失败即终止进程属于 host
// ABI（`qlh_exit`），而 L2 包不允许 extern（设计文档 §3）。调用方需要终止时
// 自己 `match`，或等 M3 的 std.proc。
//
// `Errno` 在 M2 是 `Int` 的透明别名（见 std.core），所以这里 `E` 保持泛型，
// 不把错误侧钉成具体类型；`map_ok`/`and_then_ok` 沿用旧版的约定，把错误侧
// 钉成 `Int`（与 host ABI 的状态码一致），M3 再统一到 `Errno`。

use std.option.Option as Option

/// 成功（`Ok`）或失败（`Err`）。
pub enum Result[T, E] {
    Ok(T),
    Err(E),
}

/// 是否 `Ok`。
pub fn is_ok[T, E](value: Result[T, E]) -> Bool {
    return match value {
        Result.Ok(_) => true,
        Result.Err(_) => false,
    }
}

/// 是否 `Err`。
pub fn is_err[T, E](value: Result[T, E]) -> Bool {
    return match value {
        Result.Ok(_) => false,
        Result.Err(_) => true,
    }
}

/// 成功返回值，失败返回 `fallback`。
pub fn unwrap_ok_or[T, E](value: Result[T, E], fallback: T) -> T {
    return match value {
        Result.Ok(inner) => inner,
        Result.Err(_) => fallback,
    }
}

/// 映射成功值，错误原样传递（错误类型不变）。
pub fn map_ok[T, U](value: Result[T, Int], transform: (T) -> U) -> Result[U, Int] {
    return match value {
        Result.Ok(inner) => Result.Ok(transform(inner)),
        Result.Err(error) => Result.Err(error),
    }
}

/// 映射错误值，成功值原样传递（成功类型不变）。
pub fn map_err[T, E](value: Result[T, E], transform: (E) -> E) -> Result[T, E] {
    return match value {
        Result.Ok(inner) => Result.Ok(inner),
        Result.Err(error) => Result.Err(transform(error)),
    }
}

/// 成功时用 `transform` 产出下一个 `Result`（可继续失败），错误原样传递。
pub fn and_then_ok[T, U](value: Result[T, Int], transform: (T) -> Result[U, Int]) -> Result[U, Int] {
    return match value {
        Result.Ok(inner) => transform(inner),
        Result.Err(error) => Result.Err(error),
    }
}

/// 成功就保留，失败返回 `fallback`。
pub fn or_ok[T, E](value: Result[T, E], fallback: Result[T, E]) -> Result[T, E] {
    return match value {
        Result.Ok(inner) => Result.Ok(inner),
        Result.Err(_) => fallback,
    }
}

/// `Option` 转 `Result`：`Some` → `Ok`，`None` → `Err(error)`。
pub fn ok_or[T, E](value: Option[T], error: E) -> Result[T, E] {
    return match value {
        Option.Some(inner) => Result.Ok(inner),
        Option.None => Result.Err(error),
    }
}

/// 丢掉错误，只留成功值。
pub fn to_option[T, E](value: Result[T, E]) -> Option[T] {
    return match value {
        Result.Ok(inner) => Option.Some(inner),
        Result.Err(_) => Option.None,
    }
}

/// 只留错误值，丢掉成功值。
pub fn error_to_option[T, E](value: Result[T, E]) -> Option[E] {
    return match value {
        Result.Ok(_) => Option.None,
        Result.Err(error) => Option.Some(error),
    }
}
