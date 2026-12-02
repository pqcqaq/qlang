package std.core

use std.option.Option as Option

pub fn abs(value: Int) -> Int {
    if value < 0 {
        return 0 - value
    }
    return value
}

pub fn min(left: Int, right: Int) -> Int {
    if left < right {
        return left
    }
    return right
}

pub fn max(left: Int, right: Int) -> Int {
    if left > right {
        return left
    }
    return right
}

pub fn clamp(value: Int, low: Int, high: Int) -> Int {
    if value < low {
        return low
    }
    if value > high {
        return high
    }
    return value
}

pub fn sign(value: Int) -> Int {
    if value < 0 {
        return 0 - 1
    }
    if value > 0 {
        return 1
    }
    return 0
}

pub fn compare(left: Int, right: Int) -> Int {
    if left < right {
        return 0 - 1
    }
    if left > right {
        return 1
    }
    return 0
}

pub fn diff(left: Int, right: Int) -> Int {
    if left > right {
        return left - right
    }
    return right - left
}

pub fn distance(value: Int, low: Int, high: Int) -> Int {
    if value < low {
        return low - value
    }
    if value > high {
        return value - high
    }
    return 0
}

// A zero divisor means the quotient does not exist, which is "the value is
// not there" rather than "the action failed": `Option`, not `Result`. The
// old `(value, ok)` pair let a caller read a `0` that was never computed.
pub fn div(value: Int, divisor: Int) -> Option[Int] {
    if divisor == 0 {
        return Option.None
    }
    return Option.Some(value / divisor)
}

pub fn rem(value: Int, divisor: Int) -> Option[Int] {
    if divisor == 0 {
        return Option.None
    }
    return Option.Some(value % divisor)
}

pub fn sum[N](values: [Int; N]) -> Int {
    var total = 0
    for value in values {
        total = total + value
    }
    return total
}

pub fn product[N](values: [Int; N]) -> Int {
    var total = 1
    for value in values {
        total = total * value
    }
    return total
}

pub fn average[N](values: [Int; N]) -> Int {
    if N == 0 {
        return 0
    }
    return sum(values) / N
}

pub fn min_of[N](values: [Int; N]) -> Int {
    var selected = values[0]
    for value in values {
        if value < selected {
            selected = value
        }
    }
    return selected
}

pub fn max_of[N](values: [Int; N]) -> Int {
    var selected = values[0]
    for value in values {
        if value > selected {
            selected = value
        }
    }
    return selected
}

// `median` orders its own copy: calling `array.sort` would make `std.core`
// depend on `std.array`, and `std.array` already depends on `std.core`.
pub fn median[N](values: [Int; N]) -> Int {
    if N == 0 {
        return 0
    }
    var sorted = values
    var outer = 0
    while outer < N {
        var inner = outer + 1
        while inner < N {
            if sorted[inner] < sorted[outer] {
                let current = sorted[outer]
                sorted[outer] = sorted[inner];
                sorted[inner] = current
            };
            inner = inner + 1
        }
        outer = outer + 1
    }
    return sorted[N / 2]
}
