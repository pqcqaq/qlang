package std.task

// 并发原语的语言包装（规范 docs/design/concurrency.md §4 T-04、§6 S-08/S-09）。
//
// 这里只放不需要编译器内建识别的部分：yield、cancelled、detach。
// join / 	ry_join / cancel 是编译器内建，直接 lower 到 §7 ABI，
// 不经由本包（它们在句柄上以方法形式出现）。

extern "c" fn qlrt_task_yield() -> Void

extern "c" fn qlrt_task_self() -> Task[()]

extern "c" fn qlrt_task_cancelled(task: Task[()]) -> Bool

/// 主动让出当前 fiber：把控制权交还给调度器，排到就绪队列尾部。
pub fn yield() -> Void {
    qlrt_task_yield()
}

/// 查询当前任务是否已被 cancel（取消位），供协作式取消的检查点使用。
pub fn cancelled() -> Bool {
    return qlrt_task_cancelled(qlrt_task_self())
}

/// 显式脱管：把任务所有权交给运行时，结果丢弃，结束后由运行时释放。
///
/// 函数体只调用句柄上的内建 detach 方法：跨包泛型函数以「复制函数体」
/// 的方式到达消费方，而泛型 extern 声明在 codegen 里只支持调用、不支持
/// 实例化，所以这里不直接声明泛型 extern（见 §11 变更记录）。
pub fn detach[T](task: Task[T]) -> Void {
    task.__detach()
}