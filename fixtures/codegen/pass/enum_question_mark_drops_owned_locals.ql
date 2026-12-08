// The IR shape of `?` early return when the fallible value is an enum with an
// owning payload: the failure edge must destroy the locals this scope already
// owns (here `guard`, through its drop flag check), then move the propagated
// error payload into the rebuilt enum and return it. The success path continues
// with the payload bound to `value`.
//
// `pass_through(false)` takes the error edge, so the emitted module must contain
// the guard's drop-glue check on the question-error path and the rebuild store of
// `Try.Err(payload)` next to it. The success path drops `guard` at scope exit and
// moves `value` into `Try.Ok`.
struct Leaf {
    tag: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        touch(self)
        return
    }
}

fn touch(leaf: Leaf) -> Void {
    return
}

enum Try[T] {
    Ok(T),
    Err(T),
}

fn produce(ok: Bool) -> Try[Leaf] {
    if ok {
        return Try.Ok(Leaf { tag: 1 })
    }
    return Try.Err(Leaf { tag: 2 })
}

fn pass_through(ok: Bool) -> Try[Leaf] {
    let guard: Leaf = Leaf { tag: 3 }
    let value: Leaf = produce(ok)?
    return Try.Ok(value)
}

fn main() -> Int {
    let failed: Try[Leaf] = pass_through(false)
    return 0
}