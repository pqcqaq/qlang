fn identity[T](value: T) -> T {
    return value;
}

struct Gen[T] {
    value: T,
}

impl[T] Gen[T] {
    pub fn get(self) -> T {
        return identity(self.value);
    }
}

fn main() -> Int {
    let numbers: Gen[Int] = Gen { value: 41 };
    let flags: Gen[Bool] = Gen { value: true };
    let a: Int = numbers.get();
    let b: Bool = flags.get();
    if b {
        return a + 1;
    }
    return 1;
}
