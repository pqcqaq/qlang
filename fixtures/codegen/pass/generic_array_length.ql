// 长度泛型数组 `[T; N]` 的单体实例化：同一个泛型函数在 N = 3 与 N = 4 上
// 各生成一个函数体，符号里带长度（`_len3` / `_len4`），返回类型分别是
// `[3 x i64]` 与 `[4 x i64]`。`forward` 的泛型体里再委托 `identity`，
// 由外层实例化把长度参数具体化，全程不出现 `__ql_bridge_local_` 文本特化符号。

fn identity[T, N](values: [T; N]) -> [T; N] {
    return values;
}

fn forward[T, N](values: [T; N]) -> [T; N] {
    return identity(values);
}

fn main() -> Int {
    let a: [Int; 3] = [1, 2, 3];
    let b: [Int; 4] = [10, 20, 30, 40];
    let c: [Int; 3] = identity(a);
    let d: [Int; 4] = forward(b);
    return c[0] + d[0];
}
