struct Pair {
    left: Int,
    right: [Int; 3],
}

fn pick(values: [Int; 3], index: Int) -> Int {
    return values[index]
}

fn pick_field(pairs: [Pair; 2], pair_index: Int) -> Int {
    return pairs[pair_index].right[1]
}

fn pick_nested(rows: [[Int; 2]; 2], row_index: Int) -> Int {
    return rows[row_index][1]
}

fn write_through(values: [Int; 3], index: Int) -> Int {
    var copy: [Int; 3] = values
    let slot: *mut Int = unsafe { &copy[index] }
    unsafe { *slot = 7 }
    return copy[index]
}

fn sum_loop(values: [Int; 3]) -> Int {
    var total: Int = 0
    for value in values {
        total = total + value
    }
    return total
}

fn main() -> Int {
    let values: [Int; 3] = [10, 20, 30]
    let index: Int = 1
    let pairs: [Pair; 2] = [Pair { left: 1, right: [1, 2, 3] }, Pair { left: 2, right: [4, 5, 6] }]
    let rows: [[Int; 2]; 2] = [[1, 2], [3, 4]]
    return pick(values, index) + pick_field(pairs, index) + pick_nested(rows, index) + write_through(values, index) + sum_loop(values)
}
