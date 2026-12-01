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

    pub fn flip(var self) {
        let held: T = self.first
        self.first = self.second
        self.second = held
    }
}

fn main() -> Int {
    var numbers: Pair[Int] = Pair { first: 20, second: 40 }
    var bools: Pair[Bool] = Pair { first: true, second: false }
    numbers.flip();
    bools.flip();
    let number: Int = numbers.first_of()
    let flag: Bool = bools.first_of()
    let tags: Int = numbers.tag() + bools.tag()
    if flag {
        return tags + 100
    }
    return tags + number
}
