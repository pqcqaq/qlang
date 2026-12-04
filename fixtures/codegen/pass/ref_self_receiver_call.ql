struct Bag {
    total: Int,
}

struct Holder {
    bag: Bag,
}

impl Bag {
    pub fn peek(&self) -> Int {
        return self.total
    }

    pub fn sum(&self, extra: Int) -> Int {
        return self.total + extra
    }
}

extend Bag {
    pub fn peek_twice(&self) -> Int {
        return self.peek() + self.peek()
    }
}

fn main() -> Int {
    let bag = Bag { total: 3 }
    let first = bag.peek()
    let second = bag.sum(4)
    let third = bag.peek_twice()
    let holder = Holder { bag: Bag { total: 5 } }
    let fourth = holder.bag.peek()
    let fifth = Bag { total: 6 }.peek()
    if first != 3 {
        return 1
    }
    if second != 7 {
        return 2
    }
    if third != 6 {
        return 3
    }
    if fourth != 5 {
        return 4
    }
    if fifth != 6 {
        return 5
    }
    if bag.total != 3 {
        return 6
    }
    return 42
}
