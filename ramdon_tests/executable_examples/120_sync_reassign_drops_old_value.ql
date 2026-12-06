// 重新赋值必须先析构被覆盖的旧值，且只析构一次（G7）：
// `owner = Owner { .. }` 若直接覆盖旧值，旧值占有的资源就漏掉；若在旧值已经
// 移走（`owner = pass(owner)`、`owner = owner`）时还照旧析构，同一份值就被析构
// 两次。本例子用 malloc 出来的 counter 记录析构次数，逐段校验计数：
//
//   1. 普通重赋值：旧值立即析构一次；
//   2. 自赋值 `owner = owner`：值移出去又搬回来，不能多析构一次；
//   3. `owner = pass(owner)`：旧值作为参数移进被调函数、再作为返回值搬回来，
//      赋值点不能析构（旧值已经不在 owner 里了）；
//   4. while 循环里每轮重赋值都析构上一轮的值（共 3 次）；
//   5. if 分支里重赋值同样析构旧值（1 次）。
//
// 计数全部对上才返回 42；作用域出口还会析构 owner/other 各一次，但那时已经
// 计算完返回值，不再断言。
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

fn pass(owner: Owner) -> Owner {
    return owner
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let counter: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *counter = 0
    }

    var owner: Owner = Owner { value: 10, counter: counter }
    var other: Owner = Owner { value: 20, counter: counter }

    // 1. 普通重赋值：旧值恰好析构一次。
    owner = Owner { value: 30, counter: counter }
    let after_reassign: Int = unsafe { *counter }
    if after_reassign != 1 {
        return 1
    }

    // 2. 自赋值：值移出去又搬回来，不能额外析构。
    owner = owner
    let after_self: Int = unsafe { *counter }
    if after_self != 1 {
        return 2
    }

    // 3. 经参数搬回来的整值移动：赋值点没有旧值可析构。
    owner = pass(owner)
    let after_pass: Int = unsafe { *counter }
    if after_pass != 1 {
        return 3
    }
    if owner.value != 30 {
        return 4
    }

    // 4. 循环里的重赋值：每轮都析构上一轮的值。
    var i: Int = 0
    while i < 3 {
        owner = Owner { value: 40 + i, counter: counter }
        i = i + 1
    }
    let after_loop: Int = unsafe { *counter }
    if after_loop != 4 {
        return 5
    }

    // 5. 分支里的重赋值：走到的分支析构旧值。
    var flag: Int = 1
    if flag == 1 {
        other = Owner { value: 99, counter: counter }
    }
    let after_branch: Int = unsafe { *counter }
    if after_branch != 5 {
        return 6
    }

    return 42
}
