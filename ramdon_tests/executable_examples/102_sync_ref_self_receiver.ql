struct Counter {
    total: Int,
}

impl Counter {
    pub fn seed(&self) -> Int {
        return self.total
    }

    pub fn added(&self, amount: Int) -> Int {
        return self.total + amount
    }
}

extend Counter {
    pub fn doubled(&self) -> Int {
        return self.seed() + self.seed()
    }
}

struct Guard {
    tag: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

impl Guard {
    pub fn tag_of(&self) -> Int {
        return self.tag
    }
}

fn main() -> Int {
    let counter = Counter { total: 3 }
    let first = counter.seed()
    let second = counter.added(4)
    let third = counter.doubled()
    if first != 3 {
        return 1
    }
    if second != 7 {
        return 2
    }
    if third != 6 {
        return 3
    }
    let guard = Guard { tag: 11 }
    if guard.tag_of() != 11 {
        return 4
    }
    return 42
}
