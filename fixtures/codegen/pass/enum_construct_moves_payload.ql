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

fn stage() -> Maybe {
    let leaf: Leaf = Leaf { tag: 1 }
    return Maybe.Full(leaf)
}

fn main() -> Int {
    let maybe: Maybe = stage()
    return 0
}
