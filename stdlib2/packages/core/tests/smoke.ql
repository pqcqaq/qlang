// std.core 冒烟测试：只跑纯 Qlang 路径（零 extern），`ql test stdlib2` 接线后
// 可以直接执行。断言风格与旧 stdlib 的 tests/smoke.ql 一致：辅助函数返回 0/1，
// main 汇总失败数（0 = 通过）。

use std.core.ENOENT as ENOENT
use std.core.EINVAL as EINVAL
use std.core.NO_ERROR as NO_ERROR
use std.core.StringView as StringView
use std.core.bool_to_int as bool_to_int
use std.core.errno_of_status as errno_of_status
use std.core.in_range as in_range
use std.core.int_to_bool as int_to_bool
use std.core.is_ok_status as is_ok_status
use std.core.is_zero as is_zero
use std.core.status_of_errno as status_of_errno
use std.option.Option as Option

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn check_bool(actual: Bool, expected: Bool) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn main() -> Int {
    var failures: Int = 0

    // --- Bool / Int 辅助 ---
    failures = failures + check_int(bool_to_int(true), 1)
    failures = failures + check_int(bool_to_int(false), 0)
    failures = failures + check_bool(int_to_bool(0), false)
    failures = failures + check_bool(int_to_bool(-1), true)
    failures = failures + check_bool(int_to_bool(42), true)
    failures = failures + check_bool(in_range(5, 0, 10), true)
    failures = failures + check_bool(in_range(0, 0, 10), true)
    failures = failures + check_bool(in_range(10, 0, 10), true)
    failures = failures + check_bool(in_range(11, 0, 10), false)
    failures = failures + check_bool(in_range(5, 10, 0), false)
    failures = failures + check_bool(is_zero(0), true)
    failures = failures + check_bool(is_zero(7), false)

    // --- Errno ---
    failures = failures + check_int(ENOENT, 2)
    failures = failures + check_int(EINVAL, 22)
    failures = failures + check_int(NO_ERROR, 0)
    failures = failures + check_bool(is_ok_status(0), true)
    failures = failures + check_bool(is_ok_status(3), true)
    failures = failures + check_bool(is_ok_status(0 - ENOENT), false)
    failures = failures + check_int(errno_of_status(0 - ENOENT), ENOENT)
    failures = failures + check_int(errno_of_status(0), 0)
    failures = failures + check_int(status_of_errno(ENOENT), 0 - ENOENT)
    failures = failures + check_int(status_of_errno(NO_ERROR), 0)

    // --- StringView：空视图（不需要任何宿主内存） ---
    let empty_pointer: *const U8 = none
    let empty: StringView = StringView.from_raw(empty_pointer, 0)
    failures = failures + check_int(empty.len(), 0)
    failures = failures + check_bool(empty.is_empty(), true)
    failures = failures + check_bool(empty.pointer() == empty_pointer, true)

    let empty_again: StringView = StringView.from_raw(empty_pointer, 0)
    failures = failures + check_bool(empty.equals(empty_again), true)

    let none_byte = empty.byte_at(0)
    failures = failures + check_bool(is_none_int(none_byte), true)
    let negative_byte = empty.byte_at(0 - 1)
    failures = failures + check_bool(is_none_int(negative_byte), true)

    let none_slice = empty.slice(0, 0)
    failures = failures + check_bool(is_some_view(none_slice), true)
    let bad_slice = empty.slice(0, 1)
    failures = failures + check_bool(is_none_view(bad_slice), true)
    let negative_slice = empty.slice(0 - 1, 0)
    failures = failures + check_bool(is_none_view(negative_slice), true)

    // 从可变指针构造的空视图与只读视图等价。
    let mutable_pointer: *mut U8 = none
    let from_mut: StringView = StringView.from_mut(mutable_pointer, 0)
    failures = failures + check_bool(from_mut.equals(empty), true)

    return failures
}

fn is_none_int(value: Option[Int]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}

fn is_some_view(value: Option[StringView]) -> Bool {
    return match value {
        Option.Some(_) => true,
        Option.None => false,
    }
}

fn is_none_view(value: Option[StringView]) -> Bool {
    return match value {
        Option.Some(_) => false,
        Option.None => true,
    }
}
