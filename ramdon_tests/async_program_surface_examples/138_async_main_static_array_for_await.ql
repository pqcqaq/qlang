static VALUES: [Int; 2] = [20, 22]

fn main() -> Int {
    var total = 0
    for value in VALUES {
        total = total + value
    }
    return total
}
