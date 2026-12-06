// M2 static dispatch: a bound method call must lower to the concrete
// impl/extend method of the instantiated receiver type (RFC §5.1),
// including `where` bounds, multi-bounds and calls forwarded through
// another generic function.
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
    return shout(u) + where_shout(p) + both(u) + twice(p)
}