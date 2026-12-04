struct Bag {
    total: Int,
}

struct Holder {
    bag: Bag,
}

impl Bag {
    pub fn bump(&mut self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }
}

extend Bag {
    pub fn bump_twice(&mut self, amount: Int) -> Int {
        self.bump(amount);
        self.bump(amount);
        return self.total
    }
}

fn main() -> Int {
    var bag = Bag { total: 1 }
    let first = bag.bump(40)
    var holder = Holder { bag: Bag { total: 1 } }
    let second = holder.bag.bump(40)
    var items = [Bag { total: 1 }, Bag { total: 9 }]
    let third = items[0].bump(40)
    let fourth = bag.bump_twice(20)
    if first != 41 {
        return 1
    }
    if bag.total != 81 {
        return 2
    }
    if second != 41 {
        return 3
    }
    if holder.bag.total != 41 {
        return 4
    }
    if third != 41 {
        return 5
    }
    if items[0].total != 41 {
        return 6
    }
    if items[1].total != 9 {
        return 7
    }
    if fourth != 81 {
        return 8
    }
    return 42
}
