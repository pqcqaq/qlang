// The destructor has no callable name: it runs automatically when the value
// leaves scope, so calling `drop` by hand would destroy the value twice.
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let file = File { handle: 1 }
    file.drop()
    return 0
}
