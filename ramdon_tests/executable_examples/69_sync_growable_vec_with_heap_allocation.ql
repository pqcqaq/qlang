extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

// A growable container as a method surface: `push`/`set`/`clear` take
// `var self` and write the caller's binding in place, readers take `&self`
// (a borrow, so the call site needs no `var`), and `free(move self)`
// consumes the binding so a second release is a compile error.
//
// The allocator below stays non-generic on purpose: a generic method body may
// call a concrete function, but a generic function body is not lowered on its
// own yet, so `reserve[T]` would fail the backend even from here.
struct Vec[T] {
    store: *mut T,
    length: Int,
    slots: Int,
}

fn int_element_size(pointer: *mut Int) -> Int {
    let next: *mut Int = unsafe { pointer + 1 }
    let next_bytes: Int = unsafe { next as Int }
    let base_bytes: Int = unsafe { pointer as Int }
    return next_bytes - base_bytes
}

fn reserve_bytes(store: *mut U8, bytes: Int) -> *mut U8 {
    return realloc(store, bytes)
}

impl[T] Vec[T] {
    fn new(capacity: Int) -> Vec[T] {
        var block: *mut T = none
        var capacity_now: Int = 0
        if capacity > 0 {
            let raw: *mut U8 = unsafe { block as *mut U8 }
            block = unsafe { reserve_bytes(raw, sizeof(T) * capacity) as *mut T }
            capacity_now = capacity
        }
        return Vec { store: block, length: 0, slots: capacity_now }
    }

    fn len(&self) -> Int {
        return self.length
    }

    fn capacity(&self) -> Int {
        return self.slots
    }

    fn push(var self, value: T) -> Void {
        if self.length >= self.slots {
            let wanted: Int = if self.slots < 4 {
                4
            } else {
                self.slots * 2
            }
            let raw: *mut U8 = unsafe { self.store as *mut U8 }
            self.store = unsafe { reserve_bytes(raw, sizeof(T) * wanted) as *mut T }
            self.slots = wanted
        }
        let slot: *mut T = unsafe {
            self.store + self.length
        }
        unsafe {
            *slot = value;
        }
        self.length = self.length + 1
        return
    }

    fn at(&self, index: Int) -> T {
        let slot: *mut T = unsafe {
            self.store + index
        }
        return unsafe { *slot }
    }

    fn set(var self, index: Int, value: T) -> Bool {
        if index < 0 {
            return false
        }
        if index >= self.length {
            return false
        }
        let slot: *mut T = unsafe {
            self.store + index
        }
        unsafe {
            *slot = value;
        }
        return true
    }

    fn clear(var self) -> Void {
        self.length = 0
        return
    }

    fn free(move self) -> Void {
        let raw: *mut U8 = unsafe { self.store as *mut U8 }
        free(raw)
        return
    }
}

fn main() -> Int {
    let probe: *mut Int = none
    let int_size: Int = int_element_size(probe)
    if int_size != 8 {
        return 1
    }
    var vector: Vec[Int] = Vec.new(2)
    if vector.len() != 0 {
        return 2
    }
    if vector.capacity() != 2 {
        return 3
    }
    vector.push(11)
    vector.push(22)
    if vector.len() != 2 {
        return 4
    }
    if vector.capacity() != 2 {
        return 5
    }
    let second: Int = vector.at(1)
    if second != 22 {
        return 6
    }
    vector.push(33)
    if vector.len() != 3 {
        return 7
    }
    if vector.capacity() != 4 {
        return 8
    }
    let first: Int = vector.at(0)
    let third: Int = vector.at(2)
    if first != 11 {
        return 9
    }
    if third != 33 {
        return 10
    }
    vector.push(44)
    vector.push(55)
    if vector.capacity() != 8 {
        return 11
    }
    let first_value: Int = vector.at(0)
    let second_value: Int = vector.at(1)
    let third_value: Int = vector.at(2)
    let fourth_value: Int = vector.at(3)
    let fifth_value: Int = vector.at(4)
    let total: Int = first_value + second_value + third_value + fourth_value + fifth_value
    if total != 165 {
        return 12
    }
    if !vector.set(0, 99) {
        return 14
    }
    let replaced: Int = vector.at(0)
    if replaced != 99 {
        return 15
    }
    if vector.set(9, 99) {
        return 16
    }
    vector.clear()
    if vector.len() != 0 {
        return 17
    }
    if vector.capacity() != 8 {
        return 18
    }
    vector.free()
    return 142
}
