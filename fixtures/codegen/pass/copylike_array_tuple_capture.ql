fn sum_pair(p: (Int, Int)) -> Int {
    return match p { (lo, hi) => lo + hi }
}

fn main() -> Int {
    let values: [Int; 2] = [40, 2]
    let f = (x: Int) => x + values[1]
    if f(40) != 42 {
        return 1
    }
    let pair = (38, 4)
    let g = () => pair
    let copied = g()
    if sum_pair(copied) != 42 {
        return 2
    }
    let m = move () => pair
    let moved = m()
    if sum_pair(moved) != 42 {
        return 3
    }
    return 42
}
