// A function whose declared return type is `Never` never hands a value back, so
// a call to it ends its block instead of producing one. `pick` returns on one
// path and diverges on the other, and the compiler accepts both without a
// return slot on the diverging path.
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn pick(value: Int) -> Int {
    if value > 0 {
        return value * 2
    }
    fail(3)
}

fn main() -> Int {
    return pick(5) + 32
}
