struct User {
    id: Int,
}

impl User {
    pub fn from_id(id: Int) -> User {
        return User { id }
    }

    pub fn double(x: Int) -> Int {
        return x * 2
    }

    pub fn get_id(self) -> Int {
        return self.id
    }
}

extend User {
    pub fn sentinel() -> Int {
        return 40
    }
}

fn main() -> Int {
    let user = User.from_id(1)
    let twice = User.double(21)
    let f = User.double
    return user.get_id() + twice + f(0) + User.sentinel() - 40
}
