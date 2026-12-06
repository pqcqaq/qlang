// Regression for M2-S1 trait *default* methods reached through a bound
// (RFC §5.6). `impl` blocks here only restate `name`, so the CLI synthesizes a
// per-type `extend Type` forwarder copy of `label`; the bound call
// `value.label()` must resolve by method name + instantiated receiver type to
// that copy, and the copy's own `self.name()` call has to be lowered too
// (that inner call is what previously produced "could not pick an
// instantiation for this direct call").
//
// Exit codes: 42 on success, one distinct code per failed assertion.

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

    if shout(u) != 6 {
        return 1
    }
    if shout(t) != 7 {
        return 2
    }
    if chain(t) != 13 {
        return 3
    }
    if chain(u) != 11 {
        return 4
    }
    return 42
}