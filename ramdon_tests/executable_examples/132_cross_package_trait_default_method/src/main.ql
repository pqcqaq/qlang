// A trait default method declared in `dep` is called through a generic bound, a
// direct call, a restated override, and a consumer-local impl. Every call must
// resolve to the copy emitted by `dep` without an indirect call.
use dep.make_known as make_known
use dep.make_pair as make_pair
use dep.Known as Known
use dep.Named as Named
use dep.Pair as Pair

fn read_name[T: Named](value: T) -> Int {
    return value.name()
}

pub struct Local {
    pub value: Int,
}

impl Named for Local {}

fn main() -> Int {
    let known: Known = make_known()
    let pair: Pair[Int] = make_pair(1, 2)
    let local: Local = Local { value: 1 }
    return known.name() + read_name(known) + pair.name() + local.name() + known.twice()
}