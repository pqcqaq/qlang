// `?` returns early with the error it was given and runs the same scope exit a
// `return` does: the `defer` of the frame and the destructors of its locals
// fire on the error path too, in the order `emit_scope_exit` fixes (defers
// reverse of registration, then drops reverse of declaration).
//
// `Mark` appends its stamp to a caller slot as `slot * 100 + stamp`, so each
// slot is a base 100 record of the order its cleanups ran. `trace` appends
// `slot * 100 + stamp` the same way for a `defer`.
//
// `stage` holds one dropped local and one defer, then runs three fallible steps:
// 8 halves to 4, then 2, then 1 and every step succeeds. 12 halves to 6 and
// 3, then the third step gets 3 (odd) and returns `Err(3)`; that `?` skips
// the rest of `stage` and cleans up on the way out.

enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

struct Mark {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Mark {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn trace(sink: *mut Int, stamp: Int) {
    let recorded: Int = unsafe { *sink }
    unsafe { *sink = recorded * 100 + stamp }
    return
}

fn halve(value: Int) -> Outcome[Int, Int] {
    if value % 2 != 0 {
        return Outcome.Err(value)
    }
    return Outcome.Ok(value / 2)
}

fn stage(sink: *mut Int, seed: Int) -> Outcome[Int, Int] {
    let mark: Mark = Mark { sink: sink, stamp: seed }
    defer trace(sink, 9)
    let first: Int = halve(seed)?
    let second: Int = halve(first)?
    let third: Int = halve(second)?
    return Outcome.Ok(third)
}

fn main() -> Int {
    var ok_log: Int = 0
    let ok_sink: *mut Int = unsafe { &ok_log }
    let good: Outcome[Int, Int] = stage(ok_sink, 8)
    let good_value: Int = match good {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }

    var bad_log: Int = 0
    let bad_sink: *mut Int = unsafe { &bad_log }
    let bad: Outcome[Int, Int] = stage(bad_sink, 12)
    let bad_value: Int = match bad {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }

    if good_value != 1 {
        return 2
    }
    // Success leaves through the normal end of `stage`: the defer, then the mark.
    if ok_log != 908 {
        return 3
    }
    if bad_value != 3 {
        return 4
    }
    // The error path skips the remaining halvings and cleans up the same way.
    if bad_log != 912 {
        return 5
    }
    return 42
}