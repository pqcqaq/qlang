use INPUT as DATA

struct Wrap {
    values: [Int; 2],
}

static INPUT: Wrap = Wrap { values: [20, 22] }

fn main() -> Int {
    var total = 0
    for value in DATA.values {
        total = total + value
    }
    return total
}
