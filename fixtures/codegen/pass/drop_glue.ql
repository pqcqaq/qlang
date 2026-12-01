struct Guard {
    tag: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let first = Guard { tag: 1 }
    let second = Guard { tag: 2 }
    let moved = first
    return 0
}
