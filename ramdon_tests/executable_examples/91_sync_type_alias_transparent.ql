// A transparent `type` alias names its target type exactly: a value whose
// declared type is the alias must support everything the target does. The exit
// code proves each of the four dispatch shapes -- field projection, `match` on an
// enum, `match` destructuring a struct, and an aliased generic struct literal --
// lowers instead of being rejected as "not supported ... yet".

struct Item {
    value: Int,
}

type Other = Item

enum Color {
    Red,
    Green,
}

type Shade = Color

struct Wrap[T] {
    inner: T,
}

type IntWrap = Wrap[Int]

fn field_of(item: Other) -> Int {
    return item.value
}

fn shade_code(shade: Shade) -> Int {
    return match shade {
        Color.Red => 1,
        Color.Green => 42,
    }
}

fn item_code(item: Other) -> Int {
    return match item {
        Item { value: 42, .. } => 42,
        Item { value, .. } => value,
    }
}

fn wrapped_code(wrapped: IntWrap) -> Int {
    let built: IntWrap = Wrap { inner: 2 }
    return wrapped.inner * 10 + built.inner
}

fn main() -> Int {
    let item: Other = Item { value: 42 }
    if field_of(item) != 42 {
        return 1
    }
    let shade: Shade = Color.Green
    if shade_code(shade) != 42 {
        return 2
    }
    if item_code(item) != 42 {
        return 3
    }
    let wrapped: IntWrap = Wrap { inner: 4 }
    if wrapped_code(wrapped) != 42 {
        return 4
    }
    return 42
}
