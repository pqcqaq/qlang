// `?` unwraps a fallible value or returns its error: the success edge stores
// the payload into the local the expression stands for, and the error edge
// rebuilds the error value and leaves exactly like `return` does, through
// `emit_scope_exit` — every `defer` of the frame and the destructor of every
// local declared before the `?` run on that edge too.
//
// `halve` fails on an odd input, so `stage(8)` succeeds and `stage(12)` fails
// on its third step: the IR carries both edges of every `?`, and the failure
// edge of the third one is followed by the `defer` of `trace` and the drop
// glue of `mark`.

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
    if good_value != 1 {
        return 2
    }
    if ok_log != 908 {
        return 3
    }

    var bad_log: Int = 0
    let bad_sink: *mut Int = unsafe { &bad_log }
    let bad: Outcome[Int, Int] = stage(bad_sink, 12)
    let bad_value: Int = match bad {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }
    if bad_value != 3 {
        return 4
    }
    if bad_log != 912 {
        return 5
    }
    return 42
}