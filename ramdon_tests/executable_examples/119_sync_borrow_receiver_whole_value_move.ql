// 借用接收者（`&self` / `&mut self` / `var self`）只读或原地写调用方的值，不取得
// 所有权；在这些方法体里读字段、转发给别的借用方法、原地改字段都是合法的，不能被
// 新加的“借用接收者不得整值搬出”检查误伤。整值移动（绑定、传参、`move self`）
// 则照旧合法，析构器仍然只对每份所有权跑一次。
//
// main：malloc 出来的 counter 统计析构次数；`owner` 先经历三次借用调用（peek /
// peek_via / bump / bump_via），再整值移动进 absorb（析构一次），`second.take()`
// 在 take 里析构一次，所以 runs 必须恰好是 2，其余断言分别核对借用调用读到的值。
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
    fn peek(&self) -> Int {
        return self.value
    }
    fn peek_via(&self) -> Int {
        return self.peek()
    }
    fn bump(var self) -> Int {
        self.value = self.value + 1
        return self.value
    }
    fn bump_via(var self) -> Int {
        return self.bump()
    }
    fn take(move self) -> Int {
        return self.value
    }
}

fn absorb(owner: Owner) -> Int {
    return owner.value
}

fn main() -> Int {
    let block: *mut U8 = unsafe { malloc(8) }
    let counter: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *counter = 0
    }
    var owner: Owner = Owner { value: 41, counter: counter }
    let seen: Int = owner.peek()
    let via: Int = owner.peek_via()
    let bumped: Int = owner.bump()
    let bumped_via: Int = owner.bump_via()
    let moved: Owner = owner
    let absorbed: Int = absorb(moved)
    let second: Owner = Owner { value: 1, counter: counter }
    let taken: Int = second.take()
    let runs: Int = unsafe { *counter }
    if seen != 41 {
        return 1
    }
    if via != 41 {
        return 2
    }
    if bumped != 42 {
        return 3
    }
    if bumped_via != 43 {
        return 4
    }
    if absorbed != 43 {
        return 5
    }
    if taken != 1 {
        return 6
    }
    if runs != 2 {
        return 7
    }
    return 42
}