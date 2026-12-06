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

// ── S4.2 受控阻塞作业（ABI v1.3 `qlrt_thread_spawn_blocking_borrowed`）──
//
// QL 函数值可以直接作为裸 C 函数指针传给 extern（形参类型 `(*mut U8) -> Void`），
// 因此这里把「宿主阻塞 thunk」暴露成语言原语。受控 worker 只执行 thunk，不在
// 上面跑 fiber（S-05）；env 的所有权仍归调用方，必须活到 join 返回（借用语义）。

extern "c" fn qlrt_thread_spawn_blocking_borrowed(function: (*mut U8) -> Void, env: *mut U8) -> Int

extern "c" fn qlrt_thread_wait(job: Int) -> Int

/// 把一个阻塞 thunk 派发到受控 worker 池，立即返回作业句柄（0 = 池不可用）。
///
/// `function` 在 worker 线程上执行，`env` 原样传给它；调用方负责保证 `env`
/// 指向的内存在 [`join_blocking`] 返回前不被移动或释放。
pub fn spawn_blocking(function: (*mut U8) -> Void, env: *mut U8) -> Int {
    return qlrt_thread_spawn_blocking_borrowed(function, env)
}

/// 等待阻塞作业完成：0 = 完成、1 = 未知/已回收句柄。
///
/// fiber 上调用时 park（其它 ready fiber 照常运行），根上下文调用时阻塞根上下文；
/// 两种路径都等 OS 完成事件而不是报死锁（S-10）。worker 上的 panic 不会跨过
/// fiber 边界，而是在这里转成可读 trap（A-02）。
pub fn join_blocking(job: Int) -> Int {
    return qlrt_thread_wait(job)
}