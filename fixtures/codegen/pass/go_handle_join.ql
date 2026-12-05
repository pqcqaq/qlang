// S1.5 IR 黄金样例：句柄式 `go` + `join`。
//
// 任务入口参数走运行时分配的环境缓冲区，返回值经 join 结果指针取回；
// IR 只应出现 qlrt_task_spawn / qlrt_task_join / qlrt_task_free 的 declare
// 与一个 `__go_thunk_*` 定义，不允许出现内联的旧 async 运行时。

fn compute(value: Int, scale: Int) -> Int {
    return value * scale + 1
}

fn main() -> Int {
    let handle = go compute(6, 7)
    return handle.join()
}
