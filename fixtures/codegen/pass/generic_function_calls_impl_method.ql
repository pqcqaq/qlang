struct Pair[T] {
    a: T,
    b: T,
}

impl[T] Pair[T] {
    pub fn first(self) -> T {
        return self.a;
    }
}

fn first_of[T](pair: Pair[T]) -> T {
    return pair.first();
}

fn main() -> Int {
    let numbers: Pair[Int] = Pair { a: 40, b: 2 };
    let flags: Pair[Bool] = Pair { a: true, b: false };
    let x = first_of(numbers);
    let y = first_of(flags);
    if y {
        return x + 2;
    }
    return 1;
}
