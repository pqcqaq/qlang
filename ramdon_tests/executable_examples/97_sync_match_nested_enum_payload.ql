// A `match` on an enum tests the variant by its own tag. Before this change an
// arm whose payload was itself a variant pattern -- `Outer.Wrap(Inner.Empty)` --
// was handled in two wrong ways: exhaustiveness checking treated the nested
// `Inner.Empty` path as "some arm covers Outer.Wrap", so a match listing
// `Outer.Wrap(Inner.Empty)` and `Outer.Wrap(Inner.Full)` was still reported
// as not covering `Wrap`; and the LLVM backend rejected the arm outright.
//
// Now the checker descends into a single enum payload and asks whether the arms
// cover every inner variant, and the backend compares the outer tag and the
// inner tag: the arm dispatch keeps `icmp` on the outer variant, then walks
// the payload and compares the nested variant's tag, so
// `Outer.Wrap(Inner.Empty)` and `Outer.Wrap(Inner.Full)` can be two arms
// without a `_` arm.
//
// main adds up five calls: classify(Wrap(Empty)) = 1,
// classify(Wrap(Full)) = 2, classify(Alone) = 3, unwrap(Wrap(Full)) = 8
// and unwrap(Alone) = 0 - 1 = -1, which sums to 13. 13 + 29 = 42.
enum Inner {
    Empty,
    Full,
}

enum Outer {
    Wrap(Inner),
    Alone,
}

// Both inner variants appear under the same outer variant, and there is no
// catch-all arm: the nested patterns make the match exhaustive.
fn classify(value: Outer) -> Int {
    return match value {
        Outer.Wrap(Inner.Empty) => 1,
        Outer.Wrap(Inner.Full) => 2,
        Outer.Alone => 3,
    }
}

// A binding nested in the payload still matches every `Wrap` value, and the
// binding itself stays usable in the arm body.
fn unwrap(value: Outer) -> Int {
    return match value {
        Outer.Wrap(inner) => inner_only(inner),
        Outer.Alone => 0 - 1,
    }
}

fn inner_only(inner: Inner) -> Int {
    return match inner {
        Inner.Empty => 7,
        Inner.Full => 8,
    }
}

fn main() -> Int {
    let empty = Outer.Wrap(Inner.Empty)
    let full = Outer.Wrap(Inner.Full)
    let alone = Outer.Alone
    if classify(empty) != 1 {
        return 1
    }
    if classify(full) != 2 {
        return 2
    }
    if classify(alone) != 3 {
        return 3
    }
    if unwrap(full) != 8 {
        return 4
    }
    if unwrap(alone) != 0 - 1 {
        return 5
    }
    return classify(empty) + classify(full) + classify(alone) + unwrap(full) + unwrap(alone) + 29
}