use VALUES as INPUT

const VALUES: (Int, Int) = (20, 22)

fn main() -> Int {
    var total = 0
    for value in INPUT {
        total = total + value
    }
    return total
}
