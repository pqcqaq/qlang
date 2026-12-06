// S3 IR 黄金样例：`try_join` 的两条分支。
//
// `try_join` 是 dev 规范 T-04 的非阻塞 join：先 `qlrt_task_try_join` 查询；
// 已结束走 join 分支读回结果并 `qlrt_task_free`，未结束走 detach 分支把
// 任务交给运行时收尾（A-03）。第二个 try_join 之前先 join 第一个句柄，
// 调度器因此一定跑完第二个任务，两条分支都可确定地出现在 IR 里。

fn one() -> Int {
    return 1
}

fn two() -> Int {
    return 2
}

fn main() -> Int {
    let first = go one()
    let second = go two()
    first.join()
    second.try_join()
    let third = go one()
    third.try_join()
    return 12
}