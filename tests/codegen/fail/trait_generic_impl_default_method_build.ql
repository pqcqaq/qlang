// Residual S2 limitation: a default method of a *generic* `impl` block has no
// per-type `extend` forwarder copy (the CLI skips generic impls), so a call
// through the concrete receiver cannot be statically dispatched yet. The
// backend must reject it with a clear diagnostic instead of crashing.
trait Named {
    fn name(self) -> Int
    fn label(self) -> Int { return self.name() + 1 }
}

struct Pair[T] { value: T }

impl[T] Named for Pair[T] {
    fn name(self) -> Int { return 1 }
}

fn main() -> Int {
    let pair: Pair[Int] = Pair { value: 3 }
    return pair.label()
}