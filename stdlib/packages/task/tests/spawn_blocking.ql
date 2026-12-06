use std.task.spawn_blocking as spawn_blocking
use std.task.join_blocking as join_blocking

// S4.2 QL 面的受控阻塞作业：QL 函数值作为 C 函数指针传给 worker，env 借用
// 调用方内存；owner 在 join 时等 OS 完成事件（S-10），不触发死锁 trap。

fn write_cell(pointer: *mut U8) -> Void {
    unsafe {
        let cell: *mut Int = pointer as *mut Int;
        *cell = 42;
    }
}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// fiber 里派发并等待：fiber park，根上下文 join 时不能报 deadlock。
fn blocking_in_fiber() -> Int {
    var value: Int = 0
    let pointer: *mut U8 = unsafe { (&value) as *mut U8 }
    let job = spawn_blocking(write_cell, pointer)
    if job == 0 {
        return -1
    }
    if join_blocking(job) != 0 {
        return -2
    }
    return value
}

fn main() -> Int {
    var failed = 0

    // 根上下文派发 + join。
    var value: Int = 0
    let pointer: *mut U8 = unsafe { (&value) as *mut U8 }
    let job = spawn_blocking(write_cell, pointer)
    failed = failed + check_bool(job != 0, true)
    failed = failed + check_int(join_blocking(job), 0)
    failed = failed + check_int(value, 42)
    // 句柄在第一次成功 join 后回收：重试得到"未知 job"。
    failed = failed + check_int(join_blocking(job), 1)

    // fiber 上派发 + join：根上下文 join 该 fiber 时走外部等待路径。
    let handle = go blocking_in_fiber()
    failed = failed + check_int(handle.join(), 42)

    return failed
}
