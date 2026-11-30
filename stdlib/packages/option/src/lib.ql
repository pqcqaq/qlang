package std.option

pub enum Option[T] {
    Some(T),
    None,
}

extern "c" pub fn exit(code: Int)

fn halt[T](code: Int, value: Option[T]) -> T {
    exit(code);
    return match value {
        Option.Some(inner) => inner,
        Option.None => halt(code, value),
    }
}

pub fn is_some[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => true,
        Option.None => false,
    }
}

pub fn is_none[T](value: Option[T]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}

pub fn unwrap_or[T](value: Option[T], fallback: T) -> T {
    return match value {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

pub fn unwrap[T](value: Option[T]) -> T {
    return match value {
        Option.Some(inner) => inner,
        Option.None => halt(1, value),
    }
}

pub fn expect[T](value: Option[T], code: Int) -> T {
    return match value {
        Option.Some(inner) => inner,
        Option.None => halt(code, value),
    }
}

pub fn map[T](value: Option[T], transform: (T) -> T) -> Option[T] {
    return match value {
        Option.Some(inner) => Option.Some(transform(inner)),
        Option.None => Option.None,
    }
}

pub fn and_then[T](value: Option[T], transform: (T) -> Option[T]) -> Option[T] {
    return match value {
        Option.Some(inner) => transform(inner),
        Option.None => Option.None,
    }
}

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

pub fn or[T](value: Option[T], fallback: Option[T]) -> Option[T] {
    return match value {
        Option.Some(inner) => Option.Some(inner),
        Option.None => fallback,
    }
}

pub fn flatten[T](value: Option[Option[T]]) -> Option[T] {
    return match value {
        Option.Some(inner) => inner,
        Option.None => Option.None,
    }
}
