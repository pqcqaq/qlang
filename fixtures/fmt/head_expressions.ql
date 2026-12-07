struct Pair {
    left: Int,
    right: Int,
}

fn projected_heads(value: Pair) -> Int {
    if (Pair { left: 1, right: 2 }).left > 0 {
        return 1;
    }
    while (Pair { left: 1, right: 2 }).right > 0 {
        return 2;
    }
    for item in (Pair { left: 1, right: 2 }).left {
        return 3;
    }
    match (Pair { left: 1, right: 2 }).left {
        0 => 0,
        _ => 1,
    }
}

fn bare_heads(value: Pair, flag: Bool) -> Int {
    if (Pair { left: 1, right: 2 }) {
        return 1;
    }
    while (Pair { left: 1, right: 2 }) {
        return 2;
    }
    for item in (Pair { left: 1, right: 2 }) {
        return 3;
    }
    match (Pair { left: 1, right: 2 }) {
        _ => 0,
    }
    if (((inner: Bool) => inner)(flag)) {
        return 4;
    }
    let compared = ((Pair { left: 1, right: 2 }) == value);
    return 0;
}
