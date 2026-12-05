// A method that hands its receiver on to a `move self` method transfers
// ownership, so the value is destroyed once, by the callee that received it.
//
// `wrap` cannot take `self`: taking the owner by value would copy a value
// that owns something, and the type checker rejects that as a receiver
// (`cannot ... because `Owner` owns a value with a destructor`). Written
// with `move self` the same forwarding is legal and drops exactly once:
// `Owner.dtor` bumps a caller slot, so the slot counts the destructor runs.

extern "c" {
    fn malloc(bytes: Int) -> *mut U8;
}

struct Owner {
    value: Int,
    counter: *mut Int,
}

impl Drop for Owner {
    fn drop(move self) -> Void {
        unsafe {
            *self.counter = *self.counter + 1
        }
        return
    }
}

impl Owner {
    fn consume(move self) -> Int {
        return self.value
    }

    // The receiver moves into `consume`, which owns it from there and is the
    // only place that destroys it.
    fn wrap(move self) -> Int {
        return self.consume()
    }
}

fn drive(counter: *mut Int) -> Int {
    let owner: Owner = Owner { value: 41, counter: counter }
    return owner.wrap()
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let counter: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *counter = 0
    }
    let seen: Int = drive(counter)
    let runs: Int = unsafe { *counter }
    if seen != 41 {
        return 1
    }
    if runs != 1 {
        return 2
    }
    return 42
}
