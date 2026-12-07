use std.array.all as all
use std.array.any as any
use std.array.at as at
use std.array.contains as contains
use std.array.count as count
use std.array.index_of as index_of
use std.array.is_empty as is_empty
use std.array.len as len
use std.array.reverse as reverse
use std.array.sort as sort
use std.array.Vec as Vec
use std.array.vec_alloc as vec_alloc
use std.array.vec_release as vec_release
use std.option.Option as Option
use std.option.unwrap_or as unwrap_or

/// `index_of` answers `Option[Int]`: `-1` for "absent", so a position and
/// the absence of one can be added up in one sum.
fn index_value(found: Option[Int]) -> Int {
    return match found {
        Option.Some(inner) => inner,
        Option.None => 0 - 1,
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

fn ascending(left: Int, right: Int) -> Bool {
    return left < right
}

fn descending(left: Int, right: Int) -> Bool {
    return left > right
}

fn is_large(value: Int) -> Bool {
    return value > 3
}

fn is_true(value: Bool) -> Bool {
    return value
}

fn option_int_or(value: Option[Int], fallback: Int) -> Int {
    return unwrap_or(value, fallback)
}

fn option_bool_or(value: Option[Bool], fallback: Bool) -> Bool {
    return unwrap_or(value, fallback)
}

// `Vec.get` hands back the slot pointer, not an element copy: this is the
// unsafe-borrow idiom a reader uses — an empty pointer is the miss, otherwise
// dereference to read a borrowed value (the vector stays the owner).
fn ptr_int_or(slot: *mut Int, fallback: Int) -> Int {
    let empty: *mut Int = none
    if slot == empty {
        return fallback
    }
    return unsafe { *slot }
}

fn ptr_bool_or(slot: *mut Bool, fallback: Bool) -> Bool {
    let empty: *mut Bool = none
    if slot == empty {
        return fallback
    }
    return unsafe { *slot }
}

// The three `_or` entry points are gone: they collapsed `Option`'s two
// branches into one value. A fallback is now spelled with a pointer check, as
// in `ptr_int_or` above; there is no `Option` to unwrap on the read path.

fn shape_status() -> Int {
    let four: [Int; 4] = [2, 3, 4, 5]
    let empty: [Int; 0] = []
    let flags: [Bool; 3] = [true, false, true]
    let len_status = sum_statuses([check_int(len(four), 4), check_int(len(flags), 3), check_int(len(empty), 0), check_int(len(["red", "blue"]), 2)])
    let empty_status = sum_statuses([check_bool(is_empty(four), false), check_bool(is_empty(empty), true)])
    let edge_status = sum_statuses([check_int(option_int_or(at(four, 0), 0 - 1), 2), check_int(option_int_or(at(empty, 0), 0 - 1), 0 - 1), check_int(option_int_or(at(four, 3), 0 - 1), 5), check_int(option_int_or(at(empty, 3), 0 - 1), 0 - 1), check_bool(option_bool_or(at(flags, 0), false), true), check_bool(option_bool_or(at(flags, 2), true), true)])
    let at_status = sum_statuses([
        check_int(option_int_or(at(four, 0), 99), 2),
        check_int(option_int_or(at(four, 3), 99), 5),
        check_int(option_int_or(at(four, 4), 99), 99),
        check_int(option_int_or(at(four, 0 - 1), 99), 99),
        check_int(option_int_or(at(empty, 0), 99), 99),
        check_bool(option_bool_or(at(flags, 1), true), false),
    ])
    return len_status + empty_status + edge_status + at_status
}

fn search_status() -> Int {
    let values: [Int; 5] = [2, 3, 2, 7, 2]
    let words: [String; 3] = ["red", "blue", "green"]
    let contains_status = sum_statuses([check_bool(contains(values, 3), true), check_bool(contains(values, 9), false), check_bool(contains(words, "blue"), true), check_bool(contains(words, "z"), false)])
    let index_status = sum_statuses([check_int(index_value(index_of(values, 2)), 0), check_int(index_value(index_of(values, 7)), 3), check_int(index_value(index_of(values, 9)), 0 - 1), check_int(index_value(index_of(words, "green")), 2)])
    let count_status = sum_statuses([check_int(count(values, 2), 3), check_int(count(values, 9), 0), check_int(count(words, "red"), 1), check_int(count(words, "z"), 0)])
    return contains_status + index_status + count_status
}

fn predicate_status() -> Int {
    let values: [Int; 5] = [2, 3, 7, 9, 11]
    let small: [Int; 3] = [1, 2, 3]
    let large: [Int; 3] = [5, 7, 9]
    let flags: [Bool; 4] = [true, false, true, true]
    let any_status = sum_statuses([check_bool(any(values, is_large), true), check_bool(any(small, is_large), false), check_bool(any(flags, is_true), true)])
    let all_status = sum_statuses([check_bool(all(large, is_large), true), check_bool(all(small, is_large), false), check_bool(all(flags, is_true), false)])
    return any_status + all_status
}

fn ordering_status() -> Int {
    let values: [Int; 4] = [2, 3, 4, 5]
    let flipped: [Int; 4] = reverse(values)
    let reverse_status = sum_statuses([check_int(flipped[0], 5), check_int(flipped[3], 2), check_int(len(flipped), 4)])
    let ascending_values: [Int; 5] = sort([9, 3, 5, 3, 7], ascending)
    let descending_values: [Int; 5] = sort([9, 3, 5, 3, 7], descending)
    let sort_status = sum_statuses([check_int(ascending_values[0], 3), check_int(ascending_values[4], 9), check_int(descending_values[0], 9), check_int(descending_values[4], 3)])
    let flags: [Bool; 4] = [true, false, true, false]
    let ordered_flags: [Bool; 4] = sort(flags, false_first)
    let text_status = sum_statuses([check_int(len(ordered_flags), 4), check_bool(ordered_flags[0], false), check_bool(ordered_flags[3], true)])
    return reverse_status + sort_status + text_status
}

fn false_first(left: Bool, right: Bool) -> Bool {
    return !left && right
}

fn vec_status() -> Int {
    var ints: Vec[Int] = Vec.new(2)
    let empty_status = sum_statuses([check_bool(ints.is_empty(), true), check_int(ints.len(), 0), check_int(ints.capacity(), 2)])
    ints.push(11)
    ints.push(22)
    let filled_status = sum_statuses([
        check_bool(ints.is_empty(), false),
        check_int(ints.len(), 2),
        check_int(ints.capacity(), 2),
        check_int(ptr_int_or(ints.get(0), 0), 11),
        check_int(ptr_int_or(ints.get(1), 0), 22),
        check_int(ptr_int_or(ints.get(2), 99), 99),
        check_int(ptr_int_or(ints.get(0 - 1), 99), 99),
        check_bool(ints.set(1, 44), true),
        check_bool(ints.set(5, 44), false),
    ])
    let written_status = check_int(ptr_int_or(ints.get(1), 0), 44)
    ints.push(33)
    let grown_status = sum_statuses([
        check_int(ints.len(), 3),
        check_int(ints.capacity(), 4),
        check_int(ptr_int_or(ints.get(0), 0), 11),
        check_int(ptr_int_or(ints.get(1), 0), 44),
        check_int(ptr_int_or(ints.get(2), 0), 33),
    ])
    let popped: Int = option_int_or(ints.pop(), 0 - 1)
    let pop_status = sum_statuses([
        check_int(popped, 33),
        check_int(ints.len(), 2),
        check_int(ints.capacity(), 4),
        check_int(ptr_int_or(ints.get(1), 0), 44),
    ])
    ints.clear()
    let clear_status = sum_statuses([
        check_int(ints.len(), 0),
        check_int(ints.capacity(), 4),
        check_int(ptr_int_or(ints.get(0), 77), 77),
    ])
    let size_status = check_int(sizeof(Int), 8)
    var flags: Vec[Bool] = Vec.new(0)
    flags.push(true)
    flags.push(false)
    let bool_status = sum_statuses([
        check_int(flags.len(), 2),
        check_bool(ptr_bool_or(flags.get(0), false), true),
        check_bool(ptr_bool_or(flags.get(1), true), false),
        check_bool(option_bool_or(flags.pop(), true), false),
    ])
    let alloc_status = check_int(vec_release(vec_alloc(16)), 0)
    // `free(move self)` consumes the binding, so nothing reads either vector
    // afterwards: that is the point of the receiver form.
    ints.free()
    flags.free()
    return empty_status + filled_status + written_status + grown_status + pop_status + clear_status + size_status + bool_status + alloc_status
    let alloc_block: *mut U8 = vec_alloc(16)
    let alloc_status = sum_statuses([
        check_int(vec_release(alloc_block), 0),
        // 闸门：同一个块第二次走 vec_release 会被拒绝并返回 1，不会再进
        // CRT free（未加闸门前这里是二次释放，进程以 0xC0000374 退出）。
        check_int(vec_release(alloc_block), 1),
    ])
    // `free(move self)` 消费绑定：方法面上的二次释放是编译错误
    // （local ... was used after move），不会走到运行期的双重释放；
    // 运行期闸门保护的仍是原始 vec_release 入口和伪造的 Vec 值。
    ints.free()
    flags.free()
    return empty_status + filled_status + written_status + grown_status + pop_status + clear_status + size_status + bool_status + alloc_status}

fn main() -> Int {
    return shape_status() + search_status() + predicate_status() + ordering_status() + vec_status()
}
