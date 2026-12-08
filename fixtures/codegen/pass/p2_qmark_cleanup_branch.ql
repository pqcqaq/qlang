// P2: the `?` operator on a fallible enum. The success edge stores the `Ok`
// payload into the local the expression stands for and continues; the error
// edge behaves like `return` and performs the scope cleanup of the frame: it
// destroys every owning local declared before the `?` (here `guard`, through
// its drop-flag test), then rebuilds the propagated error value and returns
// it. Both edges of every `?` are emitted even though a single call site takes
// only one of them at run time, so the module must show the guard's drop glue
// on the question-error edge next to the rebuilt `Outcome.Err`.
//
// `advance` fails on an odd seed, so `run(2)` succeeds and `run(3)` takes the
// error edge.

enum Outcome[T, E] {
    Ok(T),
    Err(E),
}

struct Guard {
    tag: Int,
}

extern "c" {
    fn release(tag: Int) -> Int
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        let _ = release(self.tag)
        return
    }
}

fn advance(seed: Int) -> Outcome[Int, Int] {
    if seed % 2 != 0 {
        return Outcome.Err(seed)
    }
    return Outcome.Ok(seed + 1)
}

fn run(seed: Int) -> Outcome[Int, Int] {
    let guard: Guard = Guard { tag: seed }
    let value: Int = advance(seed)?
    let bumped: Int = value + guard.tag
    return Outcome.Ok(bumped)
}

fn main() -> Int {
    let ok: Outcome[Int, Int] = run(2)
    let ok_value: Int = match ok {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }
    if ok_value != 5 {
        return 2
    }

    let bad: Outcome[Int, Int] = run(3)
    let bad_value: Int = match bad {
        Outcome.Ok(value) => value,
        Outcome.Err(code) => code,
    }
    if bad_value != 3 {
        return 3
    }
    return 0
}
