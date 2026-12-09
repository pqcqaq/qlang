package std.math

// std.math —— 纯 Qlang 数值函数（stdlib2 / M2）。
//
// 平台矩阵：纯 Qlang，零 extern，windows / linux / macos / bare 全部支持。
//
// M2 只有 Int 版本：语言目前没有浮点字面量（`F64` 类型本身存在于内建类型表，
// 但没有 `1.5` 这样的字面量语法，也没有浮点运算符/转换的可移植写法），所以
// Float 版本等字面量与运算就绪后再加进本包；接口先只暴露 Int，避免留半截 API。
//
// 与旧 std.core 的关系：这三个函数旧版在 std.core 里，stdlib2 按设计文档 §6
// 把数值函数集中到 std.math；语义逐字节沿用旧实现（包括 clamp 在 low > high
// 时的行为），M3 平移测试时可以直接用旧断言。

/// 两个整数中较小的一个。
pub fn min(left: Int, right: Int) -> Int {
    if left < right {
        return left
    }
    return right
}

/// 两个整数中较大的一个。
pub fn max(left: Int, right: Int) -> Int {
    if left > right {
        return left
    }
    return right
}

/// 绝对值。`Int` 最小值（-2^63）没有对应的正数，会回绕为它自己；需要处理这个
/// 边界时由调用方先判 `value == Int.MIN`（旧 std.core.abs 同样是回绕语义）。
pub fn abs(value: Int) -> Int {
    if value < 0 {
        return 0 - value
    }
    return value
}

/// 把 `value` 夹到 `[low, high]`。`low > high` 不报错，按旧实现顺序判断：
/// 先看是否小于 `low`，再看是否大于 `high`，所以此时返回值可能是 `low`。
pub fn clamp(value: Int, low: Int, high: Int) -> Int {
    if value < low {
        return low
    }
    if value > high {
        return high
    }
    return value
}
