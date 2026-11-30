struct User {
    id: Int,
}

struct Bag {
    total: Int,
}

impl User {
    pub fn from_id(id: Int) -> User {
        return User { id }
    }

    pub fn double(x: Int) -> Int {
        return x * 2
    }
}

impl Bag {
    pub fn empty() -> Bag {
        return Bag { total: 0 }
    }

    pub fn with_total(total: Int) -> Bag {
        return Bag { total }
    }

    pub fn get_total(self) -> Int {
        return self.total
    }
}

extend User {
    pub fn sentinel() -> Int {
        return 40
    }
}

fn main() -> Int {
    let user = User.from_id(41)
    if user.id != 41 {
        return 1
    }
    let twice = User.double(21)
    if twice != 42 {
        return 2
    }
    let f = User.double
    if f(4) != 8 {
        return 3
    }
    let empty = Bag.empty()
    if empty.get_total() != 0 {
        return 4
    }
    let total = Bag.with_total(User.sentinel() + 2)
    if total.get_total() != 42 {
        return 5
    }
    if Bag.with_total(twice).get_total() != 42 {
        return 6
    }
    return 42
}
