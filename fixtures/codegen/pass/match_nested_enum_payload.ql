enum Inner {
    Empty,
    Full,
}

enum Outer {
    Wrap(Inner),
    Alone,
}

fn classify(value: Outer) -> Int {
    return match value {
        Outer.Wrap(Inner.Empty) => 42,
        Outer.Wrap(Inner.Full) => 1,
        Outer.Alone => 2,
    }
}

fn inner_only(value: Inner) -> Int {
    return match value {
        Inner.Empty => 7,
        Inner.Full => 8,
    }
}

fn unwrap(value: Outer) -> Int {
    return match value {
        Outer.Wrap(inner) => inner_only(inner),
        Outer.Alone => 0 - 1,
    }
}

fn main() -> Int {
    let empty = Outer.Wrap(Inner.Empty)
    let full = Outer.Wrap(Inner.Full)
    let alone = Outer.Alone
    return classify(empty) + classify(full) + classify(alone) + unwrap(empty) + unwrap(alone)
}
