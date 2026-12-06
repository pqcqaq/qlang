// 重新赋值覆盖一个仍持有值的析构 place：在 store 之前先按 `$drop_flag` 检查并
// 析构旧值，再把新值存进去、把标志置回 true；因此“旧值 + 新值”各析构一次。
//
// 反例方向由整值移动的规则保证：`file = file` 与 `file = pass(file)` 里旧值在
// 赋值前已经移出（`$drop_flag` 被清成 false），赋值点的析构检查于是跳过，不会
// 对同一份值析构两次。
//
// main：普通重赋值一次、自赋值一次、经参数搬回一次，最后返回 42。
struct File {
    handle: Int,
}

extern "c" {
    fn release(handle: Int) -> Int
}

impl Drop for File {
    fn drop(move self) -> Void {
        let _ = release(self.handle)
        return
    }
}

fn pass(file: File) -> File {
    return file
}

fn main() -> Int {
    var file = File { handle: 1 }
    file = File { handle: 2 }
    if file.handle != 2 {
        return 1
    }
    file = file
    file = pass(file)
    if file.handle != 2 {
        return 2
    }
    return 42
}
