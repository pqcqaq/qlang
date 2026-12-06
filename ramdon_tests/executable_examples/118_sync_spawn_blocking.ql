// S4.2 ABI v1.3：`qlrt_thread_spawn_blocking_borrowed` —— QL 函数值直接作为
// C 函数指针派发到受控阻塞 worker；env 借用调用方内存，owner 在 join 时等 OS
// 完成事件（S-10：外部等待不算死锁），worker 上不跑 fiber（S-05）。
extern "c" fn qlrt_thread_spawn_blocking_borrowed(work: (*mut U8) -> Void, env: *mut U8) -> Int
extern "c" fn qlrt_thread_wait(job: Int) -> Int

fn write_first(pointer: *mut U8) -> Void {
    unsafe {
        let cell: *mut Int = pointer as *mut Int;
        *cell = 21;
    }
}

fn write_second(pointer: *mut U8) -> Void {
    unsafe {
        let cell: *mut Int = pointer as *mut Int;
        *cell = 21;
    }
}

fn main() -> Int {
    var first: Int = 0
    var second: Int = 0
    let first_pointer: *mut U8 = unsafe { (&first) as *mut U8 }
    let second_pointer: *mut U8 = unsafe { (&second) as *mut U8 }

    // 连发两个作业：池里并发执行，各自只写自己的 env。
    let first_job = qlrt_thread_spawn_blocking_borrowed(write_first, first_pointer)
    let second_job = qlrt_thread_spawn_blocking_borrowed(write_second, second_pointer)
    if first_job == 0 {
        return 1
    }
    if second_job == 0 {
        return 2
    }

    // 逆序 join：完成顺序与派发顺序无关，句柄各自对应自己的作业。
    if qlrt_thread_wait(second_job) != 0 {
        return 3
    }
    if qlrt_thread_wait(first_job) != 0 {
        return 4
    }
    // 完成记录已被回收：重试同一个句柄得到"未知 job"。
    if qlrt_thread_wait(first_job) != 1 {
        return 5
    }

    return first + second
}
