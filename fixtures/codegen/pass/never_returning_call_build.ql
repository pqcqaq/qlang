extern "c" fn exit(code: Int) -> Never

struct Maybe {
    kind: Int,
    value: Int,
}

fn fail(code: Int) -> Never {
    exit(code);
}

fn pick(value: Int) -> Int {
    let parsed: Maybe = Maybe { kind: value, value: value };
    if parsed.kind > 0 {
        return parsed.value * 2
    }
    fail(3)
}

fn main() -> Int {
    return pick(5) + 37
}
