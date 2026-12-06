// `name` and `twice` are trait default methods: `twice` also calls another
// default method through `self`. The consumer only sees the `.qi` interface, so
// these bodies must be carried as forwarder metadata.
pub trait Named {
    fn name(self) -> Int {
        return 7
    }

    fn twice(self) -> Int {
        return self.name() + self.name()
    }
}

pub struct Known {
    pub value: Int,
}

impl Named for Known {}

pub struct Pair[T] {
    pub left: T,
    pub right: T,
}

impl[T] Named for Pair[T] {}

pub fn make_known() -> Known {
    return Known { value: 3 }
}

pub fn make_pair(a: Int, b: Int) -> Pair[Int] {
    return Pair { left: a, right: b }
}