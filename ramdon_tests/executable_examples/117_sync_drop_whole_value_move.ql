// 整值移动在运行期只析构一次：带 `Drop` 的值经过“绑定 → 绑定”（first → moved）、
// “绑定 → 参数”（moved → consume）、“接收者 → 被调函数”（second.close()）三次
// 所有权转移后，析构器总共只应跑两次（consume 里一次、close 里一次），而不是每次
// 转移都跑一次，也不是源位置和被搬去的值各跑一次。
//
// 这正是“只能整值移动”规则要保护的性质：被禁止的是搬字段、拆枚举 payload、
// 搬元组槽位——那些形状会在源值里留一个洞，源值的析构器照旧对整值跑，被搬出去
// 的值也析构一次，同一份资源就释放两次。
//
// main：malloc 出来的 counter 统计析构次数；
// seen 必须 41、closed 必须 1、runs 必须 2，然后返回 42。
extern "c" {
    fn malloc(bytes: Int) -> *mut U8
}

struct Owner {
    value: Int,
    counter: *mut Int,
}

impl Drop for Owner {
    fn drop(move self) -> Void {
        unsafe {
            *self.counter = *self.counter + 1
        }
        return
    }
}

impl Owner {
    fn close(move self) -> Int {
        return self.value
    }
}

fn consume(owner: Owner) -> Int {
    return owner.value
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let counter: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *counter = 0
    }
    let first: Owner = Owner { value: 41, counter: counter }
    let moved: Owner = first
    let seen: Int = consume(moved)
    let second: Owner = Owner { value: 1, counter: counter }
    let closed: Int = second.close()
    let runs: Int = unsafe { *counter }
    if seen != 41 {
        return 1
    }
    if closed != 1 {
        return 2
    }
    if runs != 2 {
        return 3
    }
    return 42
}
