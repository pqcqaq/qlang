// P2a.1 C 函数指针边界金样：非捕获可调用值作为运行期值（形参）传给
// `extern "c"` 声明的可调用形参时，经模块级槽位 `{ code, env }` 与 C 约定
// trampoline 降级：trampoline 从槽位读 code、以 `null` env 调 env-first
// thunk；env 非 null（捕获值）走 trap，不把错误 ABI 交给 C。

extern "c" fn qlrt_extern_c_callback_apply(function: (*mut U8) -> Void, env: *mut U8) -> Int

fn forward_callable(function: (*mut U8) -> Void, env: *mut U8) -> Int {
    return qlrt_extern_c_callback_apply(function, env)
}

fn bump_cell(pointer: *mut U8) -> Void {
    unsafe {
        let cell: *mut Int = pointer as *mut Int;
        *cell = (*cell) + 1;
    }
}

fn main() -> Int {
    var value: Int = 0
    let pointer: *mut U8 = unsafe { (&value) as *mut U8 }
    let result = forward_callable(bump_cell, pointer)
    if result == 0 {
        return value
    }
    return -1
}
