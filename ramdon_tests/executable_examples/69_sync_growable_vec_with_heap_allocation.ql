extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

struct Vec[T] {
    store: *mut T,
    length: Int,
    capacity: Int,
}

fn element_size[T](pointer: *mut T) -> Int {
    let next: *mut T = unsafe { pointer + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { pointer as Int }
    return next_bytes - base_bytes
}

fn reserve[T](store: *mut T, wanted: Int) -> *mut T {
    let empty: *mut T = none
    let bytes: Int = element_size(empty) * wanted
    let raw: *mut U8 = store as *mut U8
    let grown: *mut U8 = realloc(raw, bytes)
    return grown as *mut T
}

fn vec_new[T](capacity: Int) -> Vec[T] {
    let empty: *mut T = none
    var block: *mut T = empty
    var capacity_now: Int = 0
    if capacity > 0 {
        block = reserve(empty, capacity)
        capacity_now = capacity
    }
    return Vec { store: block, length: 0, capacity: capacity_now }
}

fn vec_len[T](vector: Vec[T]) -> Int {
    return vector.length
}

fn vec_capacity[T](vector: Vec[T]) -> Int {
    return vector.capacity
}

fn vec_push[T](vector: Vec[T], value: T) -> Vec[T] {
    var block: *mut T = vector.store
    var capacity: Int = vector.capacity
    if vector.length >= capacity {
        let wanted: Int = if capacity < 4 { 4 } else { capacity * 2 }
        block = reserve(block, wanted)
        capacity = wanted
    }
    let slot: *mut T = unsafe { block + vector.length }
    unsafe {
        *slot = value;
    }
    return Vec { store: block, length: vector.length + 1, capacity: capacity }
}

fn vec_at[T](vector: Vec[T], index: Int) -> T {
    let slot: *mut T = unsafe { vector.store + index }
    return unsafe { *slot }
}

fn vec_set[T](vector: Vec[T], index: Int, value: T) -> Int {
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

fn vec_free[T](vector: Vec[T]) -> Int {
    let raw: *mut U8 = vector.store as *mut U8
    free(raw)
    return 0
}

fn main() -> Int {
    let probe: *mut Int = none
    let int_size: Int = element_size(probe)
    if int_size != 8 {
        return 1
    }
    var vector: Vec[Int] = vec_new(2)
    if vec_len(vector) != 0 {
        return 2
    }
    if vec_capacity(vector) != 2 {
        return 3
    }
    vector = vec_push(vector, 11)
    vector = vec_push(vector, 22)
    if vec_len(vector) != 2 {
        return 4
    }
    if vec_capacity(vector) != 2 {
        return 5
    }
    let second: Int = vec_at(vector, 1)
    if second != 22 {
        return 6
    }
    vector = vec_push(vector, 33)
    if vec_len(vector) != 3 {
        return 7
    }
    if vec_capacity(vector) != 4 {
        return 8
    }
    let first: Int = vec_at(vector, 0)
    let third: Int = vec_at(vector, 2)
    if first != 11 {
        return 9
    }
    if third != 33 {
        return 10
    }
    vector = vec_push(vector, 44)
    vector = vec_push(vector, 55)
    if vec_capacity(vector) != 8 {
        return 11
    }
    let first_value: Int = vec_at(vector, 0)
    let second_value: Int = vec_at(vector, 1)
    let third_value: Int = vec_at(vector, 2)
    let fourth_value: Int = vec_at(vector, 3)
    let fifth_value: Int = vec_at(vector, 4)
    let total: Int = first_value + second_value + third_value + fourth_value + fifth_value
    if total != 165 {
        return 12
    }
    if vec_set(vector, 0, 99) != 0 {
        return 14
    }
    let replaced: Int = vec_at(vector, 0)
    if replaced != 99 {
        return 15
    }
    if vec_set(vector, 9, 99) != 1 {
        return 16
    }
    if vec_free(vector) != 0 {
        return 13
    }
    return 142
}
