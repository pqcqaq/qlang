// 带析构的类型只能“整值移动”：所有权从绑定到绑定、从绑定到参数、从接收者到被调
// 函数各转移一次，每次转移都清掉源位置的析构标志，所以整条链上析构器只跑一次。
//
// 这里刻意只用合法形状（绑定移动、传参移动、`move self` 接收者移动），不搬字段、
// 不拆枚举 payload、不搬元组槽位——那些形状会让源值留一个“洞”，而析构器仍然对
// 整值跑，等于同一份资源释放两次，所以被 ql-borrowck 拒绝。
//
// main：三次整值移动之后返回 42；运行期只应看到每个 File 的 `release` 各一次。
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

impl File {
    fn close(move self) -> Int {
        return self.handle
    }
}

fn consume(file: File) -> Int {
    return file.handle
}

fn main() -> Int {
    let file = File { handle: 7 }
    let moved: File = file
    if moved.handle != 7 {
        return 1
    }
    let owned = File { handle: 9 }
    let code = consume(owned)
    if code != 9 {
        return 2
    }
    let closing = File { handle: 11 }
    let closed = closing.close()
    if closed != 11 {
        return 3
    }
    return 42
}
