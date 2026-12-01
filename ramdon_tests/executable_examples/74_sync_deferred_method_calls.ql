struct Trail {
    digits: Int,
}

impl Trail {
    pub fn mark(var self, digit: Int) {
        self.digits = self.digits * 10 + digit
        return
    }

    pub fn scale(var self, factor: Int) -> Int {
        self.digits = self.digits * factor
        return self.digits
    }

    pub fn peek(self) -> Int {
        return self.digits
    }
}

fn bump(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    var trail = Trail { digits: 0 }
    {
        // A deferred method call runs at scope exit, and deferred things run in
        // reverse registration order: 4, then 3, then 2, then 1.
        defer trail.mark(1)
        defer trail.mark(2)
        defer trail.mark(3)
        defer trail.mark(4)
    }
    if trail.digits != 4321 {
        return 1
    }

    var ordered = Trail { digits: 0 }
    {
        // Method calls and a free-function call interleave in one cleanup scope.
        defer ordered.mark(7)
        defer bump(3)
        defer ordered.scale(2)
        defer ordered.mark(8)
    }
    // Reverse order: mark(8) -> 8, scale(2) -> 16, bump, mark(7) -> 167.
    if ordered.digits != 167 {
        return 2
    }

    var borrowed = Trail { digits: 5 }
    let before = borrowed.peek()
    {
        // A `var self` receiver must write through to the caller's binding.
        defer borrowed.scale(3)
    }
    if before != 5 || borrowed.peek() != 15 {
        return 3
    }

    return 42
}
