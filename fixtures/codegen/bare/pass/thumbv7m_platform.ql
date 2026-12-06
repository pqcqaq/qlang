// S5.0 IR 黄金样例：thumbv7m 裸机平台。
//
// 与宿主金样相比，只有 `target triple` 与 `target datalayout` 两行随平台变化。
// ABI v1.3 把运行时参数的宽度固定成 u64，所以 32 位指针目标上 qlrt_* 的 env/out
// 尺寸与 memcmp 长度仍然是 i64；String 载荷 {ptr, i64} 在这个 datalayout 下也是
// 16/8，与宿主布局一致。IR 里出现三者即可证明平台化没有改动 ABI 宽度。

fn same(left: String, right: String) -> Bool {
    return left == right
}

fn mark(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let matched = scope {
        go mark(1);
        go mark(2);
        if same("hello", "hello") {
            7
        } else {
            0
        }
    }
    return matched
}
