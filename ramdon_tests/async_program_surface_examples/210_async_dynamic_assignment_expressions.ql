struct Wrap {
    values: [Int; 3],
}

fn worker(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let seed = worker(2)
    var index = 1
    var values = [3, 4, 5]
    let first = values[index] = values[0] + values[2] + seed
    var wrap = Wrap { values: [1, 2, 3] }
    let second = wrap.values[index] = first + wrap.values[2]
    return first + second + values[index] + wrap.values[index]
}
