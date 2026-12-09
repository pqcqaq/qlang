// std.math 冒烟测试：语义与旧 std.core 的 min/max/abs/clamp 一致（含边界）。

use std.math.abs as abs
use std.math.clamp as clamp
use std.math.max as max
use std.math.min as min

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    var failures: Int = 0

    failures = failures + check_int(min(3, 5), 3)
    failures = failures + check_int(min(5, 3), 3)
    failures = failures + check_int(min(4, 4), 4)
    failures = failures + check_int(min(0 - 3, 5), 0 - 3)

    failures = failures + check_int(max(3, 5), 5)
    failures = failures + check_int(max(5, 3), 5)
    failures = failures + check_int(max(4, 4), 4)
    failures = failures + check_int(max(0 - 3, 0 - 9), 0 - 3)

    failures = failures + check_int(abs(0), 0)
    failures = failures + check_int(abs(7), 7)
    failures = failures + check_int(abs(0 - 7), 7)

    failures = failures + check_int(clamp(5, 0, 10), 5)
    failures = failures + check_int(clamp(0 - 1, 0, 10), 0)
    failures = failures + check_int(clamp(11, 0, 10), 10)
    failures = failures + check_int(clamp(0, 0, 0), 0)

    // low > high：按旧实现的判断顺序，先命中 `< low`。
    failures = failures + check_int(clamp(5, 10, 2), 10)
    failures = failures + check_int(clamp(11, 10, 2), 10)
    failures = failures + check_int(clamp(1, 10, 2), 10)

    return failures
}
