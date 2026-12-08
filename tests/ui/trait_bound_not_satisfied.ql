trait Named {
    fn name(self) -> Int;
}

struct Value {
    n: Int,
}

fn shout[T: Named](value: T) -> Int {
    return value.name()
}

fn main() -> Int {
    let value: Value = Value { n: 1 }
    return shout(value)
}
