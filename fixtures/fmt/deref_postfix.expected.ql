package demo.deref_postfix

struct Work {
    field: Int,
}

fn read(work: *mut Work) -> Int {
    let x: Int = (*work).field
    let bumped: Int = (*work).field + 1
    return x + bumped
}

fn write(work: *mut Work, value: Int) {
    (*work).field = value
}

fn nested(pp: *mut *mut Work) -> Int {
    return (**pp).field
}

fn address(x: *mut Int) -> *mut Int {
    let pointer = &*x
    return pointer
}

fn cast_field(raw: *mut U8) -> Int {
    return (raw as *mut Work).field
}

fn call_through_pointer(callback: *mut (Int) -> Int, value: Int) -> Int {
    return (*callback)(value)
}

fn index_through_pointer(slot: *mut [Int; 4]) -> Int {
    return (*slot)[0]
}

fn maybe(slot: *mut Int) -> Int {
    return (*slot)?
}
