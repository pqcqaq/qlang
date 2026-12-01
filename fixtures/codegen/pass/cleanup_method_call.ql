struct Counter {
    total: Int,
}

impl Counter {
    pub fn add(var self, amount: Int) -> Int {
        self.total = self.total + amount
        return self.total
    }

    pub fn ping(self) {
        return
    }
}

fn helper(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    var counter = Counter { total: 1 }
    defer counter.ping()
    defer helper(2)
    defer counter.add(3)
    return 0
}
