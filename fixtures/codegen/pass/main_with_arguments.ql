fn argv_is_none(argv: *mut *mut U8) -> Bool {
    return argv == none
}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    if argv_is_none(argv) {
        return argc
    }
    return argc + 1
}