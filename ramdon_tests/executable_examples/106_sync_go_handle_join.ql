// 106：句柄式 `go` + `join`。
//
// `go` 是急切入队（E-01），不是同步调用；join 等待任务完成并取回返回值。

fn compute(value: Int, scale: Int) -> Int {
    return value * scale + 2
}

fn main() -> Int {
    let handle = go compute(5, 8)
    return handle.join()
}
