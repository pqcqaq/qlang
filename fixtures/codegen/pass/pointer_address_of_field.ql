struct Holder {
    value: Int
}

struct Inner {
    value: Int
}

struct Outer {
    inner: Inner
}

fn bump(holder: Holder) -> Int {
    var local: Holder = holder
    let pointer: *mut Int = unsafe { &local.value }
    unsafe {
        *pointer = *pointer + 1;
    }
    return local.value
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
    var index = 1
    let element: *mut Int = unsafe { &values[index] }
    unsafe {
        *element = 141;
    }
    if values[1] != 141 {
        return 2
    }
    var outer: Outer = Outer { inner: Inner { value: 7 } }
    let nested: *mut Int = unsafe { &outer.inner.value }
    unsafe {
        *nested = 8;
    }
    let shared: *const Int = unsafe { &holder.value }
    if unsafe { *shared } + outer.inner.value != 50 {
        return 3
    }
    if bump(holder) != 43 {
        return 4
    }
    return 42
}
