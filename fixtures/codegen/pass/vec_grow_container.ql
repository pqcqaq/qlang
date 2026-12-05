extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8;
    fn free(block: *mut U8);
}

// A growable container whose surface is methods: `push` takes `var self` and
// grows the caller's block in place (the realloc'd pointer is written back
// through the receiver), readers take `&self`, and `free(move self)` consumes
// the binding. `sizeof(T)` is the element size, so the allocating methods need
// no generic helper underneath: a generic function body is not lowered on its
// own yet, and a method of a generic type may not call one.
struct Vec[T] {
    store: *mut T,
    length: Int,
    capacity: Int,
}

impl[T] Vec[T] {
    fn new(capacity: Int) -> Vec[T] {
        let bytes: Int = sizeof(T) * capacity
        let store: *mut T = unsafe { malloc(bytes) as *mut T }
        return Vec { store: store, length: 0, capacity: capacity }
    }

    fn push(var self, value: T) -> Void {
        if self.length >= self.capacity {
            let size: Int = sizeof(T)
            let grown: Int = self.capacity * 2
            if grown < 4 {
                let next: *mut T = unsafe { realloc(self.store as *mut U8, size * 4) as *mut T }
                self.store = next
                self.capacity = 4
            } else {
                let next: *mut T = unsafe { realloc(self.store as *mut U8, size * grown) as *mut T }
                self.store = next
                self.capacity = grown
            }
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

    fn len(&self) -> Int {
        return self.length
    }

    fn free(move self) -> Void {
        let raw: *mut U8 = self.store as *mut U8
        unsafe {
            free(raw);
        }
        return
    }
}

fn main() -> Int {
    var vector: Vec[Int] = Vec.new(2)
    vector.push(11)
    vector.push(22)
    vector.push(33)
    let count: Int = vector.len()
    vector.free()
    return count
}
