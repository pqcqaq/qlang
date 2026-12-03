// `sizeof` / `alignof` are compile-time builtins: each folds to an integer
// literal during code generation, so there is no runtime call and no `sizeof`
// symbol in the object at all. The number they fold to comes from the same
// layout pass the backend uses to store the type, so a struct's `sizeof` can
// never drift from how it is actually laid out.
//
// The type argument is a *type*, not a value: `sizeof(Int)`, `sizeof(U8)`,
// `sizeof(Pair)` (a user struct), `sizeof(*mut Int)` and `alignof(U16)` all
// take a type. `sizeof(T)` inside a generic function is the instantiated
// type's size, because the bridge specializes the body per instantiation.
//
// Before this builtin the only way to ask for an element size was pointer
// arithmetic on a dummy witness pointer — `(witness + 1) as Int - witness as
// Int` — which is also why `std.memory.type_size(witness)` took a `*mut T`
// it immediately subtracted from itself. That function and its `witness`
// parameter are gone; `alloc[T](count)` and `alloc_zeroed[T](count)` now
// spell the element size `sizeof(T)`.
//
// main: `sizeof(Int)` = 8, `sizeof(U8)` = 1, `sizeof(Pair)` = 16,
// `sizeof(*mut Int)` = 8, `alignof(U16)` = 2, `alignof(Pair)` = 8,
// `width(byte_value)` = 1, `width(word_value)` = 8, and the eight add up
// to 52, so main returns 52 - 10 = 42.
struct Pair {
    first: Int,
    second: U8,
}

// A generic function whose body asks for the parameter's size. Two
// instantiations produce two different folded constants.
fn width[T](value: T) -> Int {
    let unused: T = value
    return sizeof(T)
}

fn main() -> Int {
    let a: Int = sizeof(Int)
    let b: Int = sizeof(U8)
    let c: Int = sizeof(Pair)
    let d: Int = sizeof(*mut Int)
    let e: Int = alignof(U16)
    let f: Int = alignof(Pair)
    let byte_value: U8 = 7
    let word_value: Int = 9
    let g: Int = width(byte_value)
    let h: Int = width(word_value)
    if a != 8 {
        return 1
    }
    if b != 1 {
        return 2
    }
    if c != 16 {
        return 3
    }
    if d != 8 {
        return 4
    }
    if e != 2 {
        return 5
    }
    if f != 8 {
        return 6
    }
    if g != 1 {
        return 7
    }
    if h != 8 {
        return 8
    }
    return a + b + c + d + e + f + g + h - 10
}
