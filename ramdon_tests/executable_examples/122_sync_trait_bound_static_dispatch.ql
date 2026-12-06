// Regression for M2-S1: a method call written through a generic trait bound
// must be statically dispatched to the concrete impl method of the type the
// call site instantiates (RFC §5.1). This covers an inline bound, a `where`
// bound, a multi-bound and a bound call forwarded through another generic
// function; before the fix the LLVM IR backend rejected every one of them with
// "has no body to lower" / "only supports receiver methods with a concrete
// impl/extend target type".
//
// Exit codes: 42 on success, one distinct code per failed assertion.

trait Named {
    fn name(self) -> Int
}

trait Counter {
    fn count(self) -> Int
}

struct User { id: Int }
struct Pair { left: Int, right: Int }

impl Named for User {
    fn name(self) -> Int { return self.id }
}

impl Named for Pair {
    fn name(self) -> Int { return self.left + self.right }
}

impl Counter for User {
    fn count(self) -> Int { return 1 }
}

fn shout[T: Named](value: T) -> Int {
    return value.name() + 1
}

fn where_shout[T](value: T) -> Int where T: Named {
    return value.name()
}

fn both[T: Named + Counter](value: T) -> Int {
    return value.name() + value.count()
}

fn twice[T: Named](value: T) -> Int {
    return shout(value) + value.name()
}

fn main() -> Int {
    let u = User { id: 5 }
    let p = Pair { left: 3, right: 4 }

    if shout(u) != 6 {
        return 1
    }
    if where_shout(p) != 7 {
        return 2
    }
    if both(u) != 6 {
        return 3
    }
    if twice(p) != 15 {
        return 4
    }
    return 42
}