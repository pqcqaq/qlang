struct Leaf {
    tag: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        touch(self)
        return
    }
}

fn touch(leaf: Leaf) -> Void {
    return
}

enum Maybe {
    Full(Leaf),
    Empty,
}

impl Drop for Maybe {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let maybe: Maybe = Maybe.Full(Leaf { tag: 1 })
    return 0
}
