extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

/// A diverging `if` in statement position. No arm hands a value back, so the
/// statement writes nowhere: the branches leave the function themselves.
fn stop_statement(flag: Bool) -> Int {
    if flag {
        fail(2)
    } else {
        fail(3)
    }
    return 4
}

/// The same shape bound by a `let` without an annotation. The binding is never
/// created on any path, so the initializer is lowered without a destination.
fn stop_binding(flag: Bool) -> Int {
    let value = if flag { fail(5) } else { fail(6) }
    return value
}

/// The annotated control, which type checked and lowered correctly before: the
/// declared type types the destination.
fn stop_annotated(flag: Bool) -> Int {
    let value: Int = if flag { fail(7) } else { fail(8) }
    return value
}

fn main() -> Int {
    if stop_statement(true) == 4 {
        return stop_binding(false)
    }
    return stop_annotated(true)
}
