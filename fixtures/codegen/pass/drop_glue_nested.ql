struct Inner {
    tag: Int,
}

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

struct Outer {
    inner: Inner,
    plain: Int,
}

impl Drop for Outer {
    fn drop(move self) -> Void {
        let touched = self.plain + 1
        return
    }
}

fn main() -> Int {
    let outer = Outer { inner: Inner { tag: 1 }, plain: 2 }
    return 0
}
