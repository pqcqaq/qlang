// P2a.1 负例：捕获型闭包不能跨 C 函数指针边界 —— 直接把捕获闭包字面量
// 传给 `extern "c"` 声明的可调用形参时，codegen 必须报编译期诊断，而不是
// 发出一个 env 丢失的 8B 指针（P2b `to_raw_fn_ptr` 才固化 env 存储）。

extern "c" fn qlrt_extern_c_callback_apply(function: (Int) -> Int, env: *mut U8) -> Int

fn main() -> Int {
    let step: Int = 1
    let value: Int = 0
    let pointer: *mut U8 = unsafe { (&value) as *mut U8 }
    return qlrt_extern_c_callback_apply((x: Int) => x + step, pointer)
}
