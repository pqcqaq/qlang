// &place.field and &place[index] borrow the storage behind the projection instead of
// copying the value, so a write through the pointer has to be visible through the base.
struct Inner {
    value: Int
}

struct Outer {
    inner: Inner
}

struct Holder {
    value: Int
}

fn main() -> Int {
    var holder: Holder = Holder { value: 41 }
    let field: *mut Int = unsafe { &holder.value }
    unsafe {
        *field = 42;
    }
    if holder.value != 42 {
        return 1
    }

    var values: [Int; 3] = [40, 41, 42]
    var index = 0
    while index < 3 {
        let element: *mut Int = unsafe { &values[index] }
        let current: Int = unsafe { *element }
        unsafe {
            *element = current + 100;
        }
        index = index + 1
    }

    var total = 0
    index = 0
    while index < 3 {
        total = total + values[index]
        index = index + 1
    }
    if total != 423 {
        return 2
    }

    var outer: Outer = Outer { inner: Inner { value: 7 } }
    let nested: *mut Int = unsafe { &outer.inner.value }
    unsafe {
        *nested = 8;
    }
    if outer.inner.value != 8 {
        return 3
    }

    var pair = (41, 42)
    let element: *mut Int = unsafe { &pair[1] }
    unsafe {
        *element = 43;
    }
    if pair[1] != 43 {
        return 4
    }
    if pair[0] + holder.value + outer.inner.value != 91 {
        return 5
    }
    return 42
}
