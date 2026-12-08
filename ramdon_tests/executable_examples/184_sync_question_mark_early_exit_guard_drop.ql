// P2 executable regression: the `?` operator leaves the function through the
// whole scope chain, destroying every owning local the early return skips.
//
// `early` owns a `Guard` and then calls a function that returns `Try.Err`;
// `?` propagates the error and the guard runs its destructor exactly once on
// the way out. `normal` owns a guard and takes the success path: the guard is
// destroyed once by the ordinary function scope exit instead. `Guard` appends
// its stamp as `slot * 100 + stamp`, so the counter shows the early-exit drop
// first (1) and the normal-exit drop second (102).
//
// A missing destroy (leak) and a double destroy both miss the counters; only
// exit code 42 is a success.
struct Guard {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

// Minimal two-payload result type so this single-file example needs no package.
enum Try[T] {
    Ok(T),
    Err(T),
}

fn fail() -> Try[Int] {
    return Try.Err(9)
}

fn succeed() -> Try[Int] {
    return Try.Ok(7)
}

// The guard is alive when `?` fires: the propagation must run its destructor
// (stamp 1) before the error leaves the function.
fn early(sink: *mut Int) -> Try[Int] {
    let guard: Guard = Guard { sink: sink, stamp: 1 }
    let value: Int = fail()?
    return Try.Ok(value)
}

// The guard is also alive when `?` succeeds: it is destroyed once by the
// ordinary function scope exit (stamp 2).
fn normal(sink: *mut Int) -> Try[Int] {
    let guard: Guard = Guard { sink: sink, stamp: 2 }
    let value: Int = succeed()?
    return Try.Ok(value)
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }

    let first: Try[Int] = early(sink)
    if log != 1 {
        return 1
    }

    let second: Try[Int] = normal(sink)
    // 1 * 100 + 2: the early path destroyed its guard first, the success path
    // destroyed its guard at the normal function exit.
    if log != 102 {
        return 2
    }
    return 42
}
