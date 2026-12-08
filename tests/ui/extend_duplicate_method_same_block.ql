// Two methods with the same name in one `extend` block cannot both be the method
// a call resolves to, so the duplicate is rejected at the declaration instead of
// leaving every call site ambiguous.
struct Service {
    value: Int,
}

extend Service {
    fn ping(self) -> Int {
        return self.value
    }

    fn ping(self) -> Int {
        return self.value + 1
    }
}

fn main() -> Int {
    return 0
}
