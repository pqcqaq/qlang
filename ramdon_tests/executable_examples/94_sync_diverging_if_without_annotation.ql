// An `if` none of whose branches hands control back — every branch `return`s or
// calls a function that never returns — has no value on any path, so the
// expression is the bottom type `Never`. Nothing downstream of it runs, and there
// is no value to store anywhere.
//
// The type annotation used to be what made that work: `let value: Int = if ...`
// supplied the type MIR needed for the destination temporary. Without it the
// temporary was untyped, so the backend either wrote `store void void` (invalid
// IR, rejected by clang) or, for the same `if` in statement position, gave up
// with `could not infer LLVM type for MIR local`. Neither shape produces a
// value, so neither needs a temporary: the `if` lowers as a statement and both
// branches end in `unreachable`.
//
// `route_if` binds the `if` without an annotation (the binding is unreachable,
// which is why `Never` is what `value` has). `route_stmt` puts the same `if`
// in statement position, `route_stmt_mixed` mixes a `return` branch with one that
// calls a `Never`-returning function, and `route_match` / `route_match_binding`
// do the same for `match` in statement and binding position.
// `route_annotated` keeps the annotation and has to keep working.
//
// main: route_if(false) = 2, route_stmt(false) = 10, route_stmt_mixed(true) =
// 9, route_match(1) = 6, route_match_binding(false) = 11,
// route_annotated(false) = 4, 2 + 10 + 9 + 6 + 11 + 4 = 42.
extern "c" fn exit(code: Int) -> Never

fn fail(code: Int) -> Never {
    exit(code);
}

fn route_if(flag: Bool) -> Int {
    let value = if flag { return 1 } else { return 2 }
    return value
}

fn route_stmt(flag: Bool) -> Int {
    if flag {
        return 9
    } else {
        return 10
    }
    return 11
}

fn route_stmt_mixed(flag: Bool) -> Int {
    if flag {
        return 9
    } else {
        fail(12)
    }
    return 10
}

fn route_match(kind: Int) -> Int {
    match kind {
        0 => { return 30 },
        1 => { return 6 },
        _ => { fail(31) },
    }
    return 32
}

fn route_match_binding(flag: Bool) -> Int {
    let value = match flag {
        true => { return 8 },
        false => { return 11 },
    }
    return value
}

fn route_annotated(flag: Bool) -> Int {
    let value: Int = if flag { return 6 } else { return 4 }
    return value
}

fn main() -> Int {
    return route_if(false) + route_stmt(false) + route_stmt_mixed(true) + route_match(1) + route_match_binding(false) + route_annotated(false)
}
