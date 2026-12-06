// M2 static dispatch for trait default methods reached through a bound
// (RFC §5.6): the CLI copies every forwardable default body into an
// `extend Type` block, and a bound call resolves to that per-type copy
// by method name + instantiated receiver type.
trait Named {
    fn name(self) -> Int
    fn label(self) -> Int { return self.name() + 1 }
}

struct User { id: Int }
struct Tag { value: Int }

impl Named for User {
    fn name(self) -> Int { return self.id }
}

impl Named for Tag {
    fn name(self) -> Int { return self.value * 2 }
}

fn shout[T: Named](value: T) -> Int {
    return value.label()
}

fn chain[T: Named](value: T) -> Int {
    return shout(value) + value.name()
}

fn main() -> Int {
    let u = User { id: 5 }
    let t = Tag { value: 3 }
    return shout(u) + chain(t)
}