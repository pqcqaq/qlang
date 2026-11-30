fn main() -> Int {
    var slot: Int = 7
    var index = 0
    var total = 0
    while index < 1000000 {
        let pointer: *mut Int = unsafe { &slot }
        total = total + unsafe { *pointer }
        index = index + 1
    }
    if total != 7000000 {
        return 1
    }
    return 42
}
