// S3：`scope { ... }` 是表达式，值是块尾表达式；提前 return 时仍然 join 挂载任务。
// 规范 docs/design/concurrency.md C-07 / §6 S-06。
fn work() -> Int {
    return 5
}

fn maybe_early(flag: Bool) -> Int {
    let base = scope {
        let handle = go work()
        let value = handle.join()
        value
    }
    if flag {
        return base + 1
    }
    return base + 2
}

fn main() -> Int {
    let first = scope {
        let handle = go work()
        handle.join()
    }
    return first + maybe_early(true)
}