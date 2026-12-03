// A `;`-less statement may also start with a call or an index, not only with a
// block-shaped expression. `bump(1)` and `bump(2)` on adjacent lines are two
// statements, `tally.add(4)` after a call is a third, and `values[0]` after
// `values[1]` is an index statement rather than the head of the next line's
// expression. Only a bare name still needs its `;`, because the next line may be
// its operand.
//
// The position matters, not the value: each call runs for its effect and its
// result is dropped. `TOTAL` records what ran, and the comment on each line is
// the value `TOTAL` holds right after it.
//
// main: bump(1) = 1, bump(2) = 3, tally.add(4) with a tally of 5 = 12,
// tally.add(5) = 22, the two index statements leave it at 22, bump(10) = 32,
// plus `extra` -> 42.
static TOTAL: Int = 0

struct Tally {
    value: Int,
}

impl Tally {
    pub fn add(self, amount: Int) -> Int {
        TOTAL = TOTAL + self.value + amount
        return TOTAL
    }
}

fn bump(amount: Int) -> Int {
    TOTAL = TOTAL + amount
    return TOTAL
}

fn main() -> Int {
    let tally: Tally = Tally { value: 5 }
    bump(1)
    bump(2)
    tally.add(4)
    tally.add(5)
    let values: [Int; 2] = [30, 31]
    values[0]
    values[1]
    bump(10)
    let extra: Int = 10
    return TOTAL + extra
}
