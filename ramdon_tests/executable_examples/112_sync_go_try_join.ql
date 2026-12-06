// S3：`try_join` 的非阻塞语义（规范 T-04）。
//
// 先 join 第一个句柄，调度器因此一定把队列里的第二个任务跑完；此时
// `second.try_join()` 走「已结束」分支：读回结果并释放句柄。最后再起
// 一个任务立刻 `try_join`，它还在队列里，走「未结束」分支：任务转后台、
// 结果丢弃，父任务不阻塞地继续。两条分支都不允许 trap，进程必须干净退出。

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