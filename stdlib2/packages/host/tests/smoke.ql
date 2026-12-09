// std.host 冒烟测试：只碰四个不依赖具体环境、失败也不会留下副作用的符号
// （alloc / free / memcpy / clock_ns）。文件系统、进程、控制台之类留给 M3 的
// 迁移测试（`ql test stdlib2` 的 41 例平移）。
//
// 和 std.mem 的 smoke 一样：host/ql_host.c 还没接进 `ql` 的链接，运行期用例
// 要等接线；现在先保证编译（`ql build` / emit-ir）。

use std.host.alloc as alloc
use std.host.clock_ns as clock_ns
use std.host.fd_close as fd_close
use std.host.free as free
use std.host.memcpy as memcpy
use std.host.memset as memset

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

    // --- 分配 / 释放（wrapper 返回 ABI 原值：地址 > 0，或负的 -errno） ---
    let block: Int = alloc(64)
    failures = failures + check_bool(block > 0, true)
    free(block)

    // --- memset / memcpy：地址是 host ABI 的 Int 表示，直接当参数传回 ---
    let source: Int = alloc(8)
    let destination: Int = alloc(8)
    let filled: Int = memset(source, 7, 8)
    failures = failures + check_bool(filled >= 0, true)
    let copied: Int = memcpy(destination, source, 8)
    failures = failures + check_bool(copied >= 0, true)
    free(source)
    free(destination)

    // --- 单调时钟：非负，且时间不会倒流 ---
    let first: Int = clock_ns(1)
    let second: Int = clock_ns(1)
    failures = failures + check_bool(first >= 0, true)
    failures = failures + check_bool(second >= first, true)

    // --- 错误约定：失败的 ABI 值是负的 -errno（用非法 fd 的 close 验证） ---
    let bad_close: Int = close_invalid()
    failures = failures + check_bool(bad_close < 0, true)

    return failures
}

fn close_invalid() -> Int {
    return fd_close(0 - 1)
}
