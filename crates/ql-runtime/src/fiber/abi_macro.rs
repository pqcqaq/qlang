// 15 个 `qlrt_task_*` / `qlrt_scope_*` C-ABI 包装的共享宏（宿主与裸机逐字同源）。
//
// 宿主 `fiber/abi.rs` 与裸机 `fiber/bare/abi.rs` 的符号名、参数顺序、文档与安全
// 契约完全一致；各后端只在调用点决定两处差异：
//   - 宽度参数类型：宿主 `usize`，裸机 `u64`（`thumbv7m` 的 IR 声明为 `i64`）；
//   - `stack_size == 0`：宿主取默认 16 KiB，裸机取构建期静态栈槽。
//
// 两个后端模块由 `hosted` / `bare` feature 互斥编译，共用一个 `mod` 需要改
// `fiber/mod.rs`（不在本次改动范围），因此本文件只作为 `include!` 的宏定义载体，
// 不进入模块树；它不在 `cargo fmt` 的格式化集合内是预期行为。
//
// 用法：`qlrt_task_abi!(<宽度类型>; <入口名> = (<参数 ident 列表>) <函数体块>);`
// 参数 ident 由调用点传入（而不是在宏里写死），这样函数体里的同名局部变量与形参
// 处在同一个语法上下文里，宏卫生不会把它们拆成两个不同的标识符。

macro_rules! qlrt_task_abi {
    ($width:ty; task_spawn = ($thunk:ident, $env:ident, $env_size:ident, $out_size:ident, $stack_size:ident) $body:block) => {
        /// 创建任务并立即入就绪队列（不切换），句柄归调用方所有（detached）。
        /// `thunk(env, out)` 在 fiber 上运行；`env` 按 `env_size` 拷贝一份，`out` 是
        /// 零初始化的 `out_size` 字节结果缓冲。`stack_size == 0` 用默认栈（宿主 16 KiB、
        /// 裸机构建期静态槽；裸机非 0 且超容量直接 trap）。语句形式 `go` 用 [`qlrt_scope_spawn`]。
        /// # Safety
        /// `env` 在 `env_size > 0` 时必须可读；`thunk` 必须有效。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_spawn(
            $thunk: Thunk,
            $env: *const u8,
            $env_size: $width,
            $out_size: $width,
            $stack_size: $width,
        ) -> *mut QlTask
        $body
    };
    ($width:ty; scope_spawn = ($thunk:ident, $env:ident, $env_size:ident, $out_size:ident, $stack_size:ident) $body:block) => {
        /// 创建任务并挂到最内层 nursery 作用域：`qlrt_scope_exit` 时统一 join + free。
        /// 这是语句形式 `go` 的入口（不在最初约定的 17 个 ABI 符号里，为让
        /// `qlrt_task_spawn` 保持"句柄归调用方"语义）。没有活动作用域时直接 trap。
        /// # Safety
        /// 同 [`qlrt_task_spawn`]。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_scope_spawn(
            $thunk: Thunk,
            $env: *const u8,
            $env_size: $width,
            $out_size: $width,
            $stack_size: $width,
        ) -> *mut QlTask
        $body
    };
    ($width:ty; task_join = ($task:ident) $body:block) => {
        /// 等待任务结束并返回结果缓冲；重复 join（或互相等待）会 trap。
        /// # Safety
        /// `task` 必须来自 `qlrt_task_spawn` 且尚未释放。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_join($task: *mut QlTask) -> *mut u8 $body
    };
    ($width:ty; task_try_join = ($task:ident) $body:block) => {
        /// 非阻塞查询任务是否已结束（不消费 join 状态）。
        /// # Safety
        /// 同 [`qlrt_task_join`]。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_try_join($task: *mut QlTask) -> bool $body
    };
    ($width:ty; task_result = ($task:ident) $body:block) => {
        /// 结果缓冲指针；任务未结束时返回 null。
        /// # Safety
        /// 同 [`qlrt_task_join`]。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_result($task: *mut QlTask) -> *mut u8 $body
    };
    ($width:ty; task_free = ($task:ident) $body:block) => {
        /// 释放已完成任务；挂靠 scope 的任务由 `qlrt_scope_exit` 负责释放。
        /// # Safety
        /// 释放后句柄不得再被使用。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_free($task: *mut QlTask) $body
    };
    ($width:ty; task_cancel = ($task:ident) $body:block) => {
        /// 设置协作式取消标志（不会中断正在运行的 fiber）。
        /// # Safety
        /// 同 [`qlrt_task_join`]。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_cancel($task: *mut QlTask) $body
    };
    ($width:ty; task_cancelled = ($task:ident) $body:block) => {
        /// 读取协作式取消标志；null 句柄返回 false。
        /// # Safety
        /// 同 [`qlrt_task_join`]。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_cancelled($task: *mut QlTask) -> bool $body
    };
    ($width:ty; task_detach = ($task:ident) $body:block) => {
        /// 转后台：所有权交给运行时，结果丢弃，结束后由运行时释放。
        /// 这是 `try_join` 未完成分支、`cancel` 与 `std.task.detach` 共用的落点；
        /// 已结束的任务立即释放，未结束的从 nursery 摘除并标记 detached，之后**不得**
        /// 再 join / free / cancel。
        /// # Safety
        /// `task` 必须是存活句柄；调用后句柄即失效。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_detach($task: *mut QlTask) $body
    };
    ($width:ty; task_yield = $body:block) => {
        /// 协作式让出 CPU：当前 fiber 排到就绪队列尾部。
        /// # Safety
        /// 必须在运行时上下文（根上下文或 fiber）中调用。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_yield() $body
    };
    ($width:ty; task_self = $body:block) => {
        /// 当前 fiber 句柄；根上下文（非 fiber 代码）返回 null。
        /// # Safety
        /// 无额外约束；返回的句柄只在本次执行期间有效。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_self() -> *mut QlTask $body
    };
    ($width:ty; task_park = $body:block) => {
        /// 挂起当前 fiber，直到被 `qlrt_task_wake` 唤醒；对根上下文是错误（trap）。
        /// # Safety
        /// 必须在 fiber 上调用；根上下文调用会 trap。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_park() $body
    };
    ($width:ty; task_wake = ($task:ident) $body:block) => {
        /// 唤醒被 park 的 fiber；对已完成任务是无操作。
        /// # Safety
        /// `task` 必须是存活句柄。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_task_wake($task: *mut QlTask) $body
    };
    ($width:ty; scope_enter = $body:block) => {
        /// 打开一个 nursery 作用域，其内 spawn 的任务在 `qlrt_scope_exit` 时统一 join。
        /// 裸机句柄只编码嵌套深度、从不解引用；宿主返回堆上的 `QlScope`。
        /// # Safety
        /// 无额外约束；返回的句柄必须交给配对的 `qlrt_scope_exit`。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_scope_enter() -> *mut QlScope $body
    };
    ($width:ty; scope_exit = ($scope:ident) $body:block) => {
        /// 关闭最内层作用域：按 spawn 顺序 join 并释放其内任务。
        /// # Safety
        /// `scope` 必须来自 `qlrt_scope_enter`、且是当前上下文最内层未关闭的作用域。
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn qlrt_scope_exit($scope: *mut QlScope) $body
    };
}
