struct Wrap[T] {
    value: T,
}

fn inner[U](wrapped: Wrap[U]) -> U {
    return wrapped.value;
}

fn outer[T](value: T) -> Int {
    let wrapped: Wrap[T] = Wrap { value: value };
    let back: T = inner(wrapped);
    let again = inner(wrapped);
    let _ = again;
    return 1;
}

fn main() -> Int {
    let a: Int = outer(41);
    let b: Int = outer(true);
    return a + b + 40;
}
