fn sum(left: &Int, right: &Int) -> Int {
    return *left + *right
}

fn forward(value: &Int) -> Int {
    return sum(value, value)
}

struct Pair {
    first: Int,
    second: Int,
}

fn main() -> Int {
    let pair = Pair { first: 20, second: 1 }
    var base = 21
    return forward(&base) + sum(&pair.first, &pair.second)
}
