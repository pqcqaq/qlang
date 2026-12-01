// `?` on a generic enum whose error variant carries no payload: `Maybe[T]`'s
// `None` is a unit variant, so the failure edge rebuilds `Maybe.None` out of
// nothing at all.
//
// The error edge still has to exist in the emitted module: the `?` terminator
// branches to `bb0_question_error` unconditionally, and the MIR block it names
// ends in the rebuild-then-return sequence. Only the payload store is skipped,
// because there is no payload to store.
//
// `find` fails on a non-positive input, so `check(5)` succeeds and
// `check(0 - 5)` returns `Maybe.None` early.

enum Maybe[T] {
    Some(T),
    None,
}

fn find(value: Int) -> Maybe[Int] {
    if value > 0 {
        return Maybe.Some(value)
    }
    return Maybe.None
}

fn check(value: Int) -> Maybe[Int] {
    let inner: Int = find(value)?
    return Maybe.Some(inner + 1)
}

fn main() -> Int {
    let good: Maybe[Int] = check(5)
    let good_value: Int = match good {
        Maybe.Some(value) => value,
        Maybe.None => 0,
    }
    if good_value != 6 {
        return 2
    }

    let bad: Maybe[Int] = check(0 - 5)
    let bad_value: Int = match bad {
        Maybe.Some(value) => value,
        Maybe.None => 0,
    }
    if bad_value != 0 {
        return 3
    }
    return 42
}
