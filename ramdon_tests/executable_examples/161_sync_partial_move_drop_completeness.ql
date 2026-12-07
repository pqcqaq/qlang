//! Partial moves out of structs, tuples and fixed arrays, plus overwriting a
//! field that was moved out, now destroy every owning leaf exactly once.
//!
//! Before M6b2 the checker rejected `let moved = pair.first` outright, so the
//! only way to take one field out was to rebuild the whole value. Moving a
//! field out is now tracked per owning leaf: each leaf has its own drop flag,
//! the move clears only that leaf's flag, an overwrite sets it back, and scope
//! exit destroys exactly the leaves that are still present. The stages below
//! record destruction order in a log and compare it with the expected order.

struct Leaf {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn leaf(sink: *mut Int, stamp: Int) -> Leaf {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return made
}

struct Pair {
    first: Leaf,
    second: Leaf,
}

fn pair(sink: *mut Int, a: Int, b: Int) -> Pair {
    let p: Pair = Pair { first: leaf(sink, a), second: leaf(sink, b) }
    return p
}

struct Inner {
    first: Leaf,
    second: Leaf,
}

struct Outer {
    inner: Inner,
    tag: Int,
}

struct Box[T] {
    value: T,
    marker: Leaf,
}

fn boxed[T](sink: *mut Int, value: T, stamp: Int) -> Box[T] {
    let b: Box[T] = Box { value: value, marker: leaf(sink, stamp) }
    return b
}

fn check(log: Int, want: Int) -> Int {
    if log == want {
        return 42
    }
    return 100 + (log % 100)
}

/// Moving `first` out leaves `second` to the scope exit: the moved value is
/// destroyed first (it is declared later), then the one still in the pair.
fn stage_struct_field(sink: *mut Int) -> Int {
    let p: Pair = pair(sink, 1, 2)
    let moved: Leaf = p.first
    let kept: Int = p.second.stamp
    if moved.stamp != 1 { return 90 }
    if kept != 2 { return 91 }
    return 0
}

/// Overwriting the moved field stores a fresh leaf and sets its flag back, so
/// the pair destroys the new value once and the moved one is destroyed by its
/// new owner.
fn stage_overwrite(sink: *mut Int) -> Int {
    var p: Pair = pair(sink, 1, 2)
    let moved: Leaf = p.first
    p.first = leaf(sink, 5)
    if moved.stamp != 1 { return 90 }
    return 0
}

/// Tuple elements are owning leaves too.
fn stage_tuple(sink: *mut Int) -> Int {
    let t: (Leaf, Leaf) = (leaf(sink, 1), leaf(sink, 2))
    let moved: Leaf = t[0]
    let kept: Int = t[1].stamp
    if moved.stamp != 1 { return 90 }
    if kept != 2 { return 91 }
    return 0
}

/// Fixed-length array elements: moving one element clears only that index.
fn stage_array(sink: *mut Int) -> Int {
    let items: [Leaf; 2] = [leaf(sink, 1), leaf(sink, 2)]
    let moved: Leaf = items[0]
    let kept: Int = items[1].stamp
    if moved.stamp != 1 { return 90 }
    if kept != 2 { return 91 }
    return 0
}

/// A nested field is tracked by its full path, so `inner.second` stays owned.
fn stage_nested(sink: *mut Int) -> Int {
    let o: Outer = Outer { inner: Inner { first: leaf(sink, 1), second: leaf(sink, 2) }, tag: 7 }
    let moved: Leaf = o.inner.first
    if moved.stamp != 1 { return 90 }
    if o.tag != 7 { return 91 }
    return 0
}

/// A generic field is a leaf of the instantiated type: `Box[Leaf].value` is
/// owned, and the marker leaf still runs after it.
fn stage_generic(sink: *mut Int) -> Int {
    let b: Box[Leaf] = boxed(sink, leaf(sink, 1), 2)
    let moved: Leaf = b.value
    if moved.stamp != 1 { return 90 }
    return 0
}

fn first_of(p: Pair) -> Leaf {
    return p.first
}

/// Taking a field out of a by-value parameter: the callee drops the fields it
/// keeps (`second`), the caller drops the moved value.
fn stage_param_field(sink: *mut Int) -> Int {
    let moved: Leaf = first_of(pair(sink, 1, 2))
    if moved.stamp != 1 { return 90 }
    return 0
}

fn take_first(p: Pair) -> Leaf {
    return p.first
}

/// An aggregate literal moves the field like a call argument: the pair stops
/// owning it and the array owns it instead.
fn stage_aggregate(sink: *mut Int) -> Int {
    let p: Pair = pair(sink, 1, 2)
    let parts: [Leaf; 2] = [p.first, p.second]
    if parts[0].stamp != 1 { return 90 }
    if parts[1].stamp != 2 { return 91 }
    return 0
}

/// Returning a field directly out of a by-value parameter.
fn stage_return_field(sink: *mut Int) -> Int {
    let moved: Leaf = take_first(pair(sink, 1, 2))
    if moved.stamp != 1 { return 90 }
    return 0
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }

    let s1: Int = stage_struct_field(sink)
    if s1 != 0 { return 100 + s1 }
    let c1: Int = check(log, 102)
    if c1 != 42 { return c1 }
    log = 0

    let s2: Int = stage_overwrite(sink)
    if s2 != 0 { return 100 + s2 }
    let c2: Int = check(log, 10502)
    if c2 != 42 { return c2 }
    log = 0

    let s3: Int = stage_tuple(sink)
    if s3 != 0 { return 100 + s3 }
    let c3: Int = check(log, 102)
    if c3 != 42 { return c3 }
    log = 0

    let s4: Int = stage_array(sink)
    if s4 != 0 { return 100 + s4 }
    let c4: Int = check(log, 102)
    if c4 != 42 { return c4 }
    log = 0

    let s5: Int = stage_nested(sink)
    if s5 != 0 { return 100 + s5 }
    let c5: Int = check(log, 102)
    if c5 != 42 { return c5 }
    log = 0

    let s6: Int = stage_generic(sink)
    if s6 != 0 { return 100 + s6 }
    let c6: Int = check(log, 102)
    if c6 != 42 { return c6 }
    log = 0

    let s7: Int = stage_param_field(sink)
    if s7 != 0 { return 100 + s7 }
    let c7: Int = check(log, 201)
    if c7 != 42 { return c7 }
    log = 0

    let s8: Int = stage_aggregate(sink)
    if s8 != 0 { return 100 + s8 }
    let c8: Int = check(log, 102)
    if c8 != 42 { return c8 }
    log = 0

    let s9: Int = stage_return_field(sink)
    if s9 != 0 { return 100 + s9 }
    let c9: Int = check(log, 201)
    if c9 != 42 { return c9 }

    return 42
}
