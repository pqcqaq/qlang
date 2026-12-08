// The destructor runs exactly once, when the value leaves scope, so it must take
// the value by `move self`. A plain `self` receiver copies the value and destroys
// the copy while the caller still owns and destroys the original.
struct File {
    handle: Int,
}

impl Drop for File {
    fn drop(self) -> Void {
        return
    }
}
