struct Leaf { sink: *mut Int, stamp: Int }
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
struct Pair { first: Leaf, second: Leaf }
fn pair(sink: *mut Int, a: Int, b: Int) -> Pair {
    let p: Pair = Pair { first: leaf(sink, a), second: leaf(sink, b) }
    return p
}
struct Inner { first: Leaf, second: Leaf }
struct Outer { inner: Inner, tag: Int }
struct Box[T] { value: T, marker: Leaf }
fn boxed[T](sink: *mut Int, value: T, stamp: Int) -> Box[T] {
    let b: Box[T] = Box { value: value, marker: leaf(sink, stamp) }
    return b
}
fn stage(sink: *mut Int) -> Int {
    let o: Outer = Outer { inner: Inner { first: leaf(sink, 1), second: leaf(sink, 2) }, tag: 7 }
    let moved: Leaf = o.inner.first
    if moved.stamp != 1 { return 90 }
    if o.tag != 7 { return 91 }
    return 0
}
fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    let status: Int = stage(sink)
    if status != 0 { return status }
    return log
}