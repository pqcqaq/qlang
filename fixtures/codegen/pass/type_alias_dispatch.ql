// A transparent `type` alias is the type it names, so every backend dispatch
// site has to see through it: field projection through an aliased parameter,
// `match` on an aliased enum, and an aliased generic struct literal must emit
// the same IR as the direct spellings.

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

fn wrapped_code() -> Int {
    let wrapped: IntWrap = Wrap { inner: 42 }
    return wrapped.inner
}

fn main() -> Int {
    return field_of(Item { value: 40 }) + shade_code(Color.Green) - 42 + wrapped_code() - 42
}
