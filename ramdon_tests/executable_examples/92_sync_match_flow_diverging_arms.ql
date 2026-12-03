// An `if` branch or a `match` arm that always leaves the expression — `return`,
// or a call whose callee returns `Never` — has no value, so the expression
// around it has no value on that path either. Such a branch types as the bottom
// type `Never`, which every expected type accepts, so the expression is typed by
// the branches that do produce one.
//
// `bind_if` and `bind_match` bind a variable to an `if`/`match` none of whose
// branches produces a value: the binding is unreachable, which is why `Int`
// accepts it. `routes` mixes one diverging arm with two value arms, so the
// `match` is an `Int` and the value arms decide which. `leave` leaves through a
// call to a `Never`-returning function on one path.
//
// The destructor matters as much as the values: `Stamp` is alive at the point a
// diverging arm returns, so its drop has to run on the way out. `pick(false)`
// returns 20 through the diverging arm with `DROPS` at 1.
//
// main: bind_if(false) = 2, pick(false) = 20, routes(1) = 40,
// leave(false) = 4, minus the one drop, minus 23 -> 42.
static DROPS: Int = 0

struct Stamp {
    mark: Int,
}

impl Drop for Stamp {
    fn drop(move self) -> Void {
        DROPS = DROPS + self.mark
        return
    }
}

extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn bind_if(flag: Bool) -> Int {
    let value: Int = if flag { return 1 } else { return 2 }
    return value
}

fn bind_match(flag: Bool) -> Int {
    let value: Int = match flag {
        true => { return 10 },
        false => { return 20 },
    }
    return value
}

fn pick(flag: Bool) -> Int {
    let stamp: Stamp = Stamp { mark: 1 }
    return bind_match(flag)
}

fn routes(kind: Int) -> Int {
    let chosen: Int = match kind {
        0 => { return 30 },
        1 => 40,
        _ => 2,
    }
    return chosen
}

fn leave(flag: Bool) -> Int {
    if flag {
        fail(3)
    }
    return 4
}

fn main() -> Int {
    return bind_if(false) + pick(false) + routes(1) + leave(false) - DROPS - 23
}
