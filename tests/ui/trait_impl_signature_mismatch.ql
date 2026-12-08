trait Named {
    fn name(self) -> Int;
}

struct Value {
    n: Int,
}

impl Named for Value {
    fn name(self) -> Bool {
        return true
    }
}

fn main() -> Int {
    let value: Value = Value { n: 1 }
    return value.name()
}