package std.option

// std.option —— 可选值（stdlib2 / M2）。
//
// 平台矩阵：纯 Qlang，零 extern，windows / linux / macos / bare 全部支持。
//
// 与旧 std.option 的 API 差异：**不导出 `unwrap` / `expect`**。这两个函数要
// 在失败时终止进程，而终止进程属于 host ABI（`qlh_exit`）；L2 包的硬规则是
// 「除 std.host 外不允许 extern」（设计文档 §3），所以 panic 语义不进这一层。
// 需要终止的场景：调用方自己 `match`；或由 M3 的 std.proc 提供 `exit`，
// 届时在 std.proc 里加 `unwrap_or_exit` 之类，而不是在 option 里开 extern 口子。
//
// 其余组合子与旧版逐字节同语义（参数顺序、返回类型都一样），方便 M3 用
// `ql test stdlib2` 直接平移旧测试。

/// 有值（`Some`）或没有值（`None`）。
pub enum Option[T] {
    Some(T),
    None,
}

/// 是否 `Some`。
pub fn is_some[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => true,
        Option.None => false,
    }
}

/// 是否 `None`。
pub fn is_none[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}

/// 有值就返回它，否则返回 `fallback`。
pub fn unwrap_or[T](value: Option[T], fallback: T) -> T {
    return match value {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

/// 有值时映射 `transform`，`None` 原样传递。
pub fn map[T, U](value: Option[T], transform: (T) -> U) -> Option[U] {
    return match value {
        Option.Some(inner) => Option.Some(transform(inner)),
        Option.None => Option.None,
    }
}

/// 有值时用 `transform` 产出下一个 `Option`（可继续失败），`None` 原样传递。
pub fn and_then[T, U](value: Option[T], transform: (T) -> Option[U]) -> Option[U] {
    return match value {
        Option.Some(inner) => transform(inner),
        Option.None => Option.None,
    }
}

/// 有值且 `keep(inner)` 为 `true` 才保留，否则 `None`。
pub fn filter[T](value: Option[T], keep: (T) -> Bool) -> Option[T] {
    return match value {
        Option.Some(inner) => if keep(inner) {
            Option.Some(inner)
        } else {
            Option.None
        },
        Option.None => Option.None,
    }
}

/// 有值就保留第一个，否则返回 `fallback`。
pub fn or[T](value: Option[T], fallback: Option[T]) -> Option[T] {
    return match value {
        Option.Some(inner) => Option.Some(inner),
        Option.None => fallback,
    }
}

/// 两层 `Option` 拍平：`Some(Some(x))` → `Some(x)`，`Some(None)` → `None`。
pub fn flatten[T](value: Option[Option[T]]) -> Option[T] {
    return match value {
        Option.Some(inner) => inner,
        Option.None => Option.None,
    }
}
