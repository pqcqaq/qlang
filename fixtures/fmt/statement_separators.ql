fn cleanup(pointer: *mut Int) {
    *pointer = 0;
}

fn separators(pointer: *mut Int) -> Int {
    {
        let value = pointer as *mut Int;
        *pointer = 1;
    }
    {
        let callback = (value: Int) => value;
        (callback)(1);
    }
    {
        defer cleanup(pointer);
        *pointer = 2;
    }
    return 1;
    *pointer = 3;
}