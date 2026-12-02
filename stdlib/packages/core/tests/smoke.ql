use std.core.abs as abs
use std.core.average as average
use std.core.clamp as clamp
use std.core.compare as compare
use std.core.diff as diff
use std.core.distance as distance
use std.core.div as div
use std.core.max as max
use std.core.max_of as max_of
use std.core.median as median
use std.core.min as min
use std.core.min_of as min_of
use std.core.product as product
use std.core.rem as rem
use std.core.sign as sign
use std.core.sum as sum
use std.option.Option as Option

/// `div`/`rem` answer `Option[Int]`. These two read one back out: the
/// value, or `0` when the quotient does not exist.
fn option_present(value: Option[Int]) -> Bool {
    return match value {
        Option.Some(inner) => true,
        Option.None => false,
    }
}

fn option_value(value: Option[Int]) -> Int {
    return match value {
        Option.Some(inner) => inner,
        Option.None => 0,
    }
}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

fn main() -> Int {
    let abs_status = sum_statuses([check_int(abs(0 - 7), 7), check_int(abs(7), 7), check_int(abs(0), 0)])
    let minmax_status = sum_statuses([check_int(min(3, 9), 3), check_int(min(9, 3), 3), check_int(max(3, 9), 9), check_int(max(9, 3), 9), check_int(min(5, 5), 5)])
    let clamp_status = sum_statuses([check_int(clamp(12, 3, 9), 9), check_int(clamp(5, 3, 9), 5), check_int(clamp(2, 3, 9), 3), check_int(clamp(9, 3, 9), 9)])
    let sign_status = sum_statuses([check_int(sign(0 - 5), 0 - 1), check_int(sign(0), 0), check_int(sign(5), 1)])
    let compare_status = sum_statuses([check_int(compare(3, 9), 0 - 1), check_int(compare(9, 3), 1), check_int(compare(9, 9), 0)])
    let diff_status = sum_statuses([check_int(diff(9, 3), 6), check_int(diff(3, 9), 6), check_int(diff(5, 5), 0)])
    let distance_status = sum_statuses([check_int(distance(2, 3, 9), 1), check_int(distance(10, 3, 9), 1), check_int(distance(5, 3, 9), 0)])
    let aggregate_status = sum_statuses([check_int(sum([2, 3, 4]), 9), check_int(sum([2, 3, 4, 5]), 14), check_int(product([2, 3, 4]), 24), check_int(product([2, 3, 4, 5]), 120), check_int(average([5, 8]), 6), check_int(average([3, 6, 9]), 6)])
    let extreme_status = sum_statuses([check_int(min_of([3, 9, 5]), 3), check_int(min_of([3, 9, 5, 1]), 1), check_int(max_of([3, 9, 5]), 9), check_int(max_of([3, 9, 5, 11]), 11)])
    let median_status = sum_statuses([check_int(median([9, 3, 5]), 5), check_int(median([9, 3, 5, 7]), 7), check_int(median([9, 3, 5, 7, 11]), 7)])

    let quotient: Option[Int] = div(21, 7)
    let zero_quotient: Option[Int] = div(21, 0)
    let remainder: Option[Int] = rem(22, 7)
    let zero_remainder: Option[Int] = rem(22, 0)
    let division_status = sum_statuses([check_int(option_value(quotient), 3), check_bool(option_present(zero_quotient), false), check_int(option_value(remainder), 1), check_bool(option_present(zero_remainder), false)])

    let negative_status = sum_statuses([check_int(sum([0 - 2, 3, 4]), 5), check_int(average([0 - 6, 0 - 3]), 0 - 4), check_int(min_of([0 - 5, 0 - 1]), 0 - 5), check_int(max_of([0 - 5, 0 - 1]), 0 - 1), check_int(median([0 - 9, 0 - 3, 0 - 5]), 0 - 5)])

    return abs_status + minmax_status + clamp_status + sign_status + compare_status + diff_status + distance_status + aggregate_status + extreme_status + median_status + division_status + negative_status
}
