struct Wrap[T] {
    value: T,
}

fn identity[T](value: T) -> T {
    return value;
}

fn unwrap[T](wrapped: Wrap[T]) -> T {
    return wrapped.value;
}

fn main() -> Int {
    let a: Int = identity(41);
    let b: Bool = identity(true);
    let c: Int = unwrap(Wrap { value: 1 });
    if b {
        return a + c;
    }
    return 1;
}
