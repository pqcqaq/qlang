extern "c" {
    fn qlrt_chan_new(element_size: Int, capacity: Int) -> *mut U8
    fn qlrt_chan_send(channel: *mut U8, value: *const U8) -> Int
    fn qlrt_chan_recv(channel: *mut U8) -> *mut U8
    fn qlrt_atomic_alloc(bytes: Int) -> *mut U8
    fn qlrt_atomic_load_i64(cell: *mut U8, order: Int) -> Int
    fn qlrt_atomic_store_i64(cell: *mut U8, value: Int, order: Int) -> Void
    fn qlrt_thread_sleep(millis: Int) -> Void
}

fn main() -> Int {
    let channel = qlrt_chan_new(8, 2)
    let value: Int = 11
    let slot: *const Int = unsafe { &value }
    qlrt_chan_send(channel, slot as *const U8)
    let received: *mut U8 = qlrt_chan_recv(channel)
    let cell = qlrt_atomic_alloc(8)
    qlrt_atomic_store_i64(cell, 5, 4)
    let loaded = qlrt_atomic_load_i64(cell, 4)
    qlrt_thread_sleep(1)
    return loaded + 7
}
