struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn tag(self) -> Int {
        return 1
    }

    pub fn first_of(self) -> T {
        return self.first
    }

    pub fn replace_first(var self, value: T) {
        self.first = value
    }
}

fn main() -> Int {
    var pair: Pair[Int] = Pair { first: 20, second: 21 }
    pair.replace_first(42)
    let first: Int = pair.first_of()
    return pair.tag() + first
}
