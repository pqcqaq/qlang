//! A `for` loop whose iterable is a projected field (`holder.items`,
//! `outer.inner.items`, `holder.pair`) now consumes the projected value
//! soundly: lowering moves the projection into a loop temporary, the loop
//! hands each element to the loop item, and the loop's remainder cleanup drops
//! the elements a `break` skipped. Borrowed receivers stay rejected by the M6b2
//! field-move diagnostic because the caller still owns and destroys the fields.
//!
//! Before M6c2b the projected iterable fell back to the copy path: every
//! element was copied and the container still destroyed its own copy at scope
//! exit, so destructions were logged twice (or, with `malloc`/`free` payloads,
//! the heap was corrupted). The stages below record destruction order in a log
//! and compare it with the single-destruction order.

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

struct Holder {
    items: [Leaf; 2],
}

struct Inner {
    items: [Leaf; 2],
}

struct Outer {
    inner: Inner,
    tag: Int,
}

struct Pair {
    pair: (Leaf, Leaf),
}

struct Tags {
    tags: [Int; 2],
}

impl Tags {
    /// A borrowed receiver can still loop over a copyable iterable.
    fn total(&self) -> Int {
        var sum: Int = 0
        for tag in self.tags {
            sum = sum + tag
        }
        return sum
    }
}

/// Consuming a projected field of a local: each element is destroyed once with
/// its loop item, and the other fields of the container stay usable.
fn stage_field_array(sink: *mut Int) -> Int {
    let holder: Holder = Holder { items: [leaf(sink, 1), leaf(sink, 2)] }
    for item in holder.items {
        let _ = item.stamp
    }
    return 0
}

/// A deep projection (`outer.inner.items`) is moved through a temporary too.
fn stage_nested_field(sink: *mut Int) -> Int {
    let outer: Outer = Outer { inner: Inner { items: [leaf(sink, 1), leaf(sink, 2)] }, tag: 7 }
    for item in outer.inner.items {
        let _ = item.stamp
    }
    if outer.tag != 7 { return 90 }
    return 0
}

/// A struct field whose value is a tuple: the loop consumes the tuple slot.
fn stage_tuple_slot(sink: *mut Int) -> Int {
    let holder: Pair = Pair { pair: (leaf(sink, 1), leaf(sink, 2)) }
    for item in holder.pair {
        let _ = item.stamp
    }
    return 0
}

/// A by-value parameter owns its fields, so the callee may give the projected
/// field away.
fn scan(holder: Holder) -> Int {
    var seen: Int = 0
    for item in holder.items {
        seen = seen + item.stamp
    }
    return seen
}

fn stage_by_value_param(sink: *mut Int) -> Int {
    let seen: Int = scan(Holder { items: [leaf(sink, 1), leaf(sink, 2)] })
    if seen != 3 { return 90 }
    return 0
}

/// A `break` leaves elements for the remainder cleanup; together with the ones
/// the loop already consumed they are destroyed exactly once, in order.
fn stage_break(sink: *mut Int) -> Int {
    let holder: Holder = Holder { items: [leaf(sink, 1), leaf(sink, 2)] }
    for item in holder.items {
        if item.stamp == 1 {
            break
        }
    }
    return 0
}

fn stage_break_tail(sink: *mut Int) -> Int {
    let holder: Holder = Holder { items: [leaf(sink, 3), leaf(sink, 4)] }
    for item in holder.items {
        let _ = item.stamp
        break
    }
    return 0
}

fn stage_borrowed_copy_loop() -> Int {
    let tags: Tags = Tags { tags: [3, 4] }
    let sum: Int = tags.total()
    if sum != 7 { return 90 }
    return 0
}

fn check(log: Int, want: Int) -> Int {
    if log == want {
        return 42
    }
    return 100 + (log % 100)
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }

    let s1: Int = stage_field_array(sink)
    if s1 != 0 { return 100 + s1 }
    let c1: Int = check(log, 102)
    if c1 != 42 { return c1 }
    log = 0

    let s2: Int = stage_nested_field(sink)
    if s2 != 0 { return 100 + s2 }
    let c2: Int = check(log, 102)
    if c2 != 42 { return c2 }
    log = 0

    let s3: Int = stage_tuple_slot(sink)
    if s3 != 0 { return 100 + s3 }
    let c3: Int = check(log, 102)
    if c3 != 42 { return c3 }
    log = 0

    let s4: Int = stage_by_value_param(sink)
    if s4 != 0 { return 100 + s4 }
    let c4: Int = check(log, 102)
    if c4 != 42 { return c4 }
    log = 0

    let s5: Int = stage_break(sink)
    if s5 != 0 { return 100 + s5 }
    let c5: Int = check(log, 102)
    if c5 != 42 { return c5 }
    log = 0

    let s6: Int = stage_break_tail(sink)
    if s6 != 0 { return 100 + s6 }
    let c6: Int = check(log, 304)
    if c6 != 42 { return c6 }
    log = 0

    let s7: Int = stage_borrowed_copy_loop()
    if s7 != 0 { return 100 + s7 }
    let c7: Int = check(log, 0)
    if c7 != 42 { return c7 }

    return 42
}