package std.array

use std.option.Option as Option

pub fn len[T, N](values: [T; N]) -> Int {
    return N
}

pub fn is_empty[T, N](values: [T; N]) -> Bool {
    return N == 0
}

/// `at` reports an out of range index as `Option.None`: a fallback parameter
/// could not tell "the index missed" from "the element equals the fallback".
pub fn at[T, N](values: [T; N], index: Int) -> Option[T] {
    if index < 0 {
        return Option.None
    }
    var current_index = 0
    for value in values {
        if current_index == index {
            return Option.Some(value)
        };
        current_index = current_index + 1
    }
    return Option.None
}

pub fn first_or[T, N](values: [T; N], fallback: T) -> T {
    for value in values {
        return value
    }
    return fallback
}

pub fn last_or[T, N](values: [T; N], fallback: T) -> T {
    var last = fallback
    for value in values {
        last = value
    }
    return last
}

pub fn contains[T, N](values: [T; N], needle: T) -> Bool {
    for value in values {
        if value == needle {
            return true
        }
    }
    return false
}

pub fn index_of[T, N](values: [T; N], needle: T) -> Int {
    var index = 0
    for value in values {
        if value == needle {
            return index
        };
        index = index + 1
    }
    return 0 - 1
}

pub fn count[T, N](values: [T; N], needle: T) -> Int {
    var matches = 0
    for value in values {
        if value == needle {
            matches = matches + 1
        }
    }
    return matches
}

pub fn any[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if matches(value) {
            return true
        }
    }
    return false
}

pub fn all[T, N](values: [T; N], matches: (T) -> Bool) -> Bool {
    for value in values {
        if !matches(value) {
            return false
        }
    }
    return true
}

pub fn reverse[T, N](values: [T; N]) -> [T; N] {
    var result = values
    var index = 0
    for value in values {
        result[index] = values[N - index - 1];
        index = index + 1
    }
    return result
}

/// `sort` orders a copy with a caller supplied comparator, so one function
/// serves every element type.
pub fn sort[T, N](values: [T; N], before: (T, T) -> Bool) -> [T; N] {
    var ordered = values
    var outer = 0
    while outer < N {
        var inner = outer + 1
        while inner < N {
            if before(ordered[inner], ordered[outer]) {
                let current = ordered[outer]
                ordered[outer] = ordered[inner];
                ordered[inner] = current
            };
            inner = inner + 1
        }
        outer = outer + 1
    }
    return ordered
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
