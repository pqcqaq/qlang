package std.array

use std.core.all_bools as core_all_bools
use std.core.any_bools as core_any_bools
use std.core.average_ints as core_average_ints
use std.core.max_ints as core_max_ints
use std.core.min_ints as core_min_ints
use std.core.none_bools as core_none_bools
use std.core.product_ints as core_product_ints
use std.core.sum_ints as core_sum_ints

pub fn first_array[T, N](values: [T; N]) -> T {
    return values[0]
}

pub fn last_array[T, N](values: [T; N]) -> T {
    var last = values[0]
    for value in values {
        last = value
    }
    return last
}

pub fn at_array_or[T, N](values: [T; N], index: Int, fallback: T) -> T {
    var current_index = 0
    for value in values {
        if current_index == index {
            return value
        };
        current_index = current_index + 1
    }
    return fallback
}

pub fn contains_array[T, N](values: [T; N], needle: T) -> Bool {
    for value in values {
        if value == needle {
            return true
        }
    }
    return false
}

pub fn count_array[T, N](values: [T; N], needle: T) -> Int {
    var count = 0
    for value in values {
        if value == needle {
            count = count + 1
        }
    }
    return count
}

pub fn count_mismatches_array[T, N](actual: [T; N], expected: [T; N]) -> Int {
    var count = 0
    var index = 0
    for value in actual {
        if value != expected[index] {
            count = count + 1
        };
        index = index + 1
    }
    return count
}

pub fn len_array[T, N](values: [T; N]) -> Int {
    return N
}

pub fn reverse_array[T, N](values: [T; N]) -> [T; N] {
    var result = values
    var index = 0
    for value in values {
        result[index] = values[N - index - 1];
        index = index + 1
    }
    return result
}

pub fn repeat_array[T, N](value: T) -> [T; N] {
    return [value; N]
}

pub fn sum_int_array[N](values: [Int; N]) -> Int {
    return core_sum_ints(values)
}

pub fn product_int_array[N](values: [Int; N]) -> Int {
    return core_product_ints(values)
}

pub fn average_int_array[N](values: [Int; N]) -> Int {
    return core_average_ints(values)
}

pub fn max_int_array[N](values: [Int; N]) -> Int {
    return core_max_ints(values)
}

pub fn min_int_array[N](values: [Int; N]) -> Int {
    return core_min_ints(values)
}

pub fn all_bool_array[N](values: [Bool; N]) -> Bool {
    return core_all_bools(values)
}

pub fn any_bool_array[N](values: [Bool; N]) -> Bool {
    return core_any_bools(values)
}

pub fn none_bool_array[N](values: [Bool; N]) -> Bool {
    return core_none_bools(values)
}
extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

/// The allocator stays non-generic so that a generic container body only ever
/// calls a concrete function: bridging a generic body into a dependent package
/// can forward concrete helpers, but it cannot forward an extern declaration.
pub fn vec_alloc(bytes: Int) -> *mut U8 {
    let empty: *mut U8 = none
    return realloc(empty, bytes)
}

pub fn vec_release(block: *mut U8) -> Int {
    free(block)
    return 0
}

pub struct Vec[T] {
    store: *mut T,
    length: Int,
    capacity: Int,
}

/// Element byte size read out of a null `getelementptr`: stepping a `*mut T`
/// by one moves a whole element, so the byte distance between the two null
/// addresses is exactly one element. Every operation below repeats it inline
/// because a generic body forwarded into a consuming package can not call another
/// generic function of this package.
pub fn vec_element_size[T](pointer: *mut T) -> Int {
    let next: *mut T = unsafe { pointer + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { pointer as Int }
    return next_bytes - base_bytes
}

pub fn vec_new[T](capacity: Int) -> Vec[T] {
    let empty: *mut T = none
    var store: *mut T = empty
    var capacity_now: Int = 0
    if capacity > 0 {
        let step: *mut T = unsafe { empty + 1 }
        let step_bytes: Int = unsafe { step as Int }
        let base_bytes: Int = unsafe { empty as Int }
        let bytes: Int = (step_bytes - base_bytes) * capacity
        let raw: *mut U8 = vec_alloc(bytes)
        store = raw as *mut T
        capacity_now = capacity
    }
    return Vec { store: store, length: 0, capacity: capacity_now }
}

pub fn vec_len[T](vector: Vec[T]) -> Int {
    return vector.length
}

pub fn vec_capacity[T](vector: Vec[T]) -> Int {
    return vector.capacity
}

pub fn vec_is_empty[T](vector: Vec[T]) -> Bool {
    return vector.length == 0
}

pub fn vec_at_or[T](vector: Vec[T], index: Int, fallback: T) -> T {
    if index < 0 {
        return fallback
    }
    if index >= vector.length {
        return fallback
    }
    let slot: *mut T = unsafe { vector.store + index }
    return unsafe { *slot }
}

/// Writing goes through the shared element storage, so the caller keeps its own
/// `Vec` and only gets a status back: `0` when the element was written and
/// `1` when the index is outside the current length.
pub fn vec_set[T](vector: Vec[T], index: Int, value: T) -> Int {
    if index < 0 {
        return 1
    }
    if index >= vector.length {
        return 1
    }
    let slot: *mut T = unsafe { vector.store + index }
    unsafe {
        *slot = value;
    }
    return 0
}

/// Appending grows geometrically: capacity starts at four and doubles, and the
/// elements that were already stored are copied into the larger block.
pub fn vec_push[T](vector: Vec[T], value: T) -> Vec[T] {
    var store: *mut T = vector.store
    var capacity: Int = vector.capacity
    if vector.length >= capacity {
        let wanted: Int = if capacity < 4 { 4 } else { capacity * 2 }
        let empty: *mut T = none
        let step: *mut T = unsafe { empty + 1 }
        let step_bytes: Int = unsafe { step as Int }
        let base_bytes: Int = unsafe { empty as Int }
        let bytes: Int = (step_bytes - base_bytes) * wanted
        let raw: *mut U8 = vec_alloc(bytes)
        let grown: *mut T = raw as *mut T
        var index: Int = 0
        while index < vector.length {
            let source_slot: *mut T = unsafe { store + index }
            let destination_slot: *mut T = unsafe { grown + index }
            let element: T = unsafe { *source_slot }
            unsafe {
                *destination_slot = element;
            }
            index = index + 1
        }
        store = grown
        capacity = wanted
    }
    let slot: *mut T = unsafe { store + vector.length }
    unsafe {
        *slot = value;
    }
    return Vec { store: store, length: vector.length + 1, capacity: capacity }
}

pub fn vec_pop[T](vector: Vec[T]) -> Vec[T] {
    if vector.length == 0 {
        return vector
    }
    return Vec { store: vector.store, length: vector.length - 1, capacity: vector.capacity }
}

pub fn vec_clear[T](vector: Vec[T]) -> Vec[T] {
    return Vec { store: vector.store, length: 0, capacity: vector.capacity }
}

pub fn vec_free[T](vector: Vec[T]) -> Int {
    let empty: *mut T = none
    if vector.store == empty {
        return 0
    }
    let raw: *mut U8 = vector.store as *mut U8
    vec_release(raw)
    return 0
}
