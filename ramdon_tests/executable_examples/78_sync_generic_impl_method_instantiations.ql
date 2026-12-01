// Generic `impl` methods: one body per type instantiation of the target type.
//
// `Pair[T]` stores `T` by value, so its layout depends on `T`:
// `Pair[Int]` is `{ i64, i64 }` and `Pair[Bool]` is `{ i1, i1 }`. One
// shared body would have to pick one layout and miscompile the other, so each
// method is lowered once per instantiation, under its own `__inst_<Type>`
// symbol: `ql_1_first_of__inst_Int` returns `i64`, `ql_1_first_of__inst_Bool`
// returns `i1`. Dropping the `__inst_` suffix collapses the two into one symbol
// and this program returns the wrong value.
//
// `flip` takes `var self`, which is passed by reference, and swaps the two
// fields through a `T`-typed local, so the substitution has to reach locals and
// not only the signature.
//
// Exit codes: 42 on success, other codes when a specialization is wrong.

struct Pair[T] {
    first: T,
    second: T,
}

impl[T] Pair[T] {
    pub fn tag(self) -> Int {
        return 1
    }

    pub fn first_of(self) -> T {
        return self.first
    }

    pub fn flip(var self) {
        let held: T = self.first
        self.first = self.second
        self.second = held
    }
}

fn main() -> Int {
    var numbers: Pair[Int] = Pair { first: 20, second: 21 }
    var bools: Pair[Bool] = Pair { first: false, second: true }

    numbers.flip();
    bools.flip();

    let number: Int = numbers.first_of()
    let flag: Bool = bools.first_of()
    let tags: Int = numbers.tag() + bools.tag()

    // `Bool` is `{ i1, i1 }`: reading it with the `Int` specialization would
    // read the wrong field width and never take this branch.
    if flag {
        return tags * number
    }
    return 0
}
