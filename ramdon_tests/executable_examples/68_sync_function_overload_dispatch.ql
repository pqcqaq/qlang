fn pick(value: Int) -> Int {
    return value + 1
}

fn pick(value: Bool) -> Int {
    return 2
}

fn pick[T](value: T) -> Int {
    return 3
}

fn max(left: Int, right: Int) -> Int {
    if left > right {
        return left
    }
    return right
}

fn max[N](values: [Int; N]) -> Int {
    var largest: Int = values[0]
    for value in values {
        if value > largest {
            largest = value
        }
    }
    return largest
}

fn main() -> Int {
    let scaled = pick(40)
    if scaled != 41 {
        return scaled
    }
    let flagged = pick(true)
    if flagged != 2 {
        return flagged
    }
    let wider = max(3, 8)
    if wider != 8 {
        return wider
    }
    let widest = max([3, 9, 4])
    if widest != 9 {
        return widest
    }
    return scaled + flagged + wider + widest - 60
}
