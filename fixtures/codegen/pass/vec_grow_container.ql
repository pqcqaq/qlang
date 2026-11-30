extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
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

fn vec_new[T](capacity: Int) -> Vec[T] {
    let probe: *mut T = none
    let bytes: Int = element_size(probe) * capacity
    let store: *mut T = unsafe { malloc(bytes) as *mut T }
    return Vec { store: store, length: 0, capacity: capacity }
}

fn vec_push[T](vector: Vec[T], value: T) -> Vec[T] {
    var store: *mut T = vector.store
    var capacity: Int = vector.capacity
    if vector.length >= capacity {
        let probe: *mut T = none
        let size: Int = element_size(probe)
        let grown: Int = capacity * 2
        if grown < 4 {
            let next: *mut T = unsafe { realloc(store as *mut U8, size * 4) as *mut T }
            store = next
            capacity = 4
        } else {
            let next: *mut T = unsafe { realloc(store as *mut U8, size * grown) as *mut T }
            store = next
            capacity = grown
        }
    }
    let slot: *mut T = unsafe { store + vector.length }
    unsafe {
        *slot = value;
    }
    return Vec { store: store, length: vector.length + 1, capacity: capacity }
}

fn vec_len[T](vector: Vec[T]) -> Int {
    return vector.length
}

fn main() -> Int {
    var vector: Vec[Int] = vec_new(2)
    vector = vec_push(vector, 11)
    vector = vec_push(vector, 22)
    vector = vec_push(vector, 33)
    let raw: *mut U8 = unsafe { vector.store as *mut U8 }
    unsafe {
        free(raw);
    }
    return vec_len(vector)
}