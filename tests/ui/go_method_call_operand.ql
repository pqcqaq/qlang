struct Counter {
    value: Int,
}

extend Counter {
    fn bump(move self) -> Int {
        return self.value + 1
    }
}

fn main() -> Int {
    let counter = Counter { value: 0 }
    go counter.bump()
    return 0
}
