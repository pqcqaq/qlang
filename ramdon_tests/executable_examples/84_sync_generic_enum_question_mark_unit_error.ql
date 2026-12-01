// `?` on a generic enum whose error variant carries no payload. `Maybe[T]`'s
// `None` is a unit variant, so the failure edge has nothing to read out of the
// operand before it rebuilds `Maybe.None` and returns it.
//
// The failing path is the point of this example: before the fix the emitter
// branched to a `bb0_question_error` label it never defined, so the module did
// not even assemble. Now the label exists and carries the early return.
//
// `find` fails on a non-positive input, so `check(5)` resumes with 5 and
// returns `Maybe.Some(6)`, while `check(0 - 5)` returns `Maybe.None`.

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
