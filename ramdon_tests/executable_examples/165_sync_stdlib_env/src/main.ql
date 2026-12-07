// `165_sync_stdlib_env`: `std.env` 的最小可用面 —— host `argc/argv` 视图、
// 环境变量读取、当前工作目录，以及这三者返回堆上 `String` 时的所有权。
//
// 这个示例是项目示例（import 了 stdlib 包），由 `ql run` 驱动。它刻意不读
// 进程自己拿不到的东西：argv 的内容取决于调用方，这里只做结构性检查
// （数量与 argc 一致、`at(0)` 非空、越界索引为 `None`、每个拿到的字节都可
// 以被 free 掉），不假设调用时带了哪些参数。
//
// 退出码：42 = 通过；11..17 定位失败断言。示例保持静默，由
// `crates/ql-cli/tests/executable_examples.rs` 的项目用例断言 42 与无输出。

use std.env.Args as Args
use std.env.args as env_args
use std.env.cwd as cwd
use std.env.free_string as free_string
use std.env.get as get
use std.option.Option as Option
use std.string.String.{is_empty, len}

const STATUS_OK: Int = 42
const FAIL_COUNT: Int = 11
const FAIL_EMPTY: Int = 12
const FAIL_RANGE: Int = 13
const FAIL_OWNERSHIP: Int = 14
const FAIL_ENV: Int = 15
const FAIL_CWD: Int = 16

/// `Option` 身份：`None` -> 0；`Some(text)` -> 0 且释放 `text`，否则 1。
/// 这里用 `""` 当哨兵，`at` 返回的 `Some` 不会带空串之外的歧义。
fn none_status(value: Option[String]) -> Int {
    let text = match value {
        Option.Some(item) => item,
        Option.None => "",
    }
    if text.is_empty() {
        return 0
    }
    return free_string(text)
}

/// 遍历所有 `argc` 个位置：每个都必须是 `Some`、非空、并且是一个可以正常
/// 释放的堆块（`free_string` 返回 0）。返回失败个数。
fn free_args(view: Args) -> Int {
    var failures = 0
    var index = 0
    while index < view.count() {
        let value = view.at(index)
        let text = match value {
            Option.Some(item) => item,
            Option.None => "",
        }
        if text.is_empty() {
            failures = failures + 1
        } else {
            failures = failures + free_string(text)
        }
        index = index + 1
    }
    return failures
}

/// `get`：已定义变量读到非空值、释放返回块；未定义变量必须是 `None`；
/// 非法名字必须被拒绝（返回 `None`）而不是崩溃。
fn env_status() -> Int {
    let path_value = get("PATH")
    let path = match path_value {
        Option.Some(text) => text,
        Option.None => "",
    }
    if path.is_empty() {
        return 1
    }
    if free_string(path) != 0 {
        return 2
    }

    let missing_value = get("QL_ENV_EXAMPLE_MISSING_216")
    let missing = match missing_value {
        Option.Some(text) => text,
        Option.None => "",
    }
    if !missing.is_empty() {
        free_string(missing)
        return 3
    }

    if none_status(get("")) != 0 {
        return 4
    }
    if none_status(get("PATH=1")) != 0 {
        return 5
    }
    return 0
}

/// `cwd`：非空、可释放、连续两次调用一致。
fn cwd_status() -> Int {
    let first_value = cwd()
    let first = match first_value {
        Option.Some(text) => text,
        Option.None => "",
    }
    if first.is_empty() {
        return 1
    }

    let second_value = cwd()
    let second = match second_value {
        Option.Some(text) => text,
        Option.None => "",
    }
    let same = first.len() == second.len()
    if free_string(first) != 0 {
        return 2
    }
    if second.is_empty() {
        return 3
    }
    if free_string(second) != 0 {
        return 4
    }
    if !same {
        return 5
    }
    return 0
}

fn main(argc: Int, argv: *mut *mut U8) -> Int {
    let view: Args = env_args(argc, argv)
    if view.count() != argc {
        return FAIL_COUNT
    }
    if view.count() < 1 {
        return FAIL_EMPTY
    }
    // 越界索引是 `None`，不是垃圾指针。
    if none_status(view.at(0 - 1)) != 0 {
        return FAIL_RANGE
    }
    if none_status(view.at(view.count())) != 0 {
        return FAIL_RANGE
    }
    if free_args(view) != 0 {
        return FAIL_OWNERSHIP
    }
    if env_status() != 0 {
        return FAIL_ENV
    }
    if cwd_status() != 0 {
        return FAIL_CWD
    }
    return STATUS_OK
}
