extend Int {
    fn twice(self) -> Int {
        return self * 2
    }
}

extend Int {
    fn twice(self) -> Int {
        return self + self
    }
}

fn main() -> Int {
    return 21.twice()
}