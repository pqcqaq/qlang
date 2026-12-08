struct Counter {
    value: Int,
}

extend Counter {
    fn inc(self) -> Int {
        return self.value + 1
    }
}

fn main(counter: Counter) -> Int {
    return counter.reset()
}
