extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn pick(flag: Bool) -> Int {
    let value: Int = match flag {
        true => { fail(2) },
        false => 42,
    }
    return value
}

fn main() -> Int {
    return pick(false)
}
