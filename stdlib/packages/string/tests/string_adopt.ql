// std.string.adopt 的所有权补强测试：外部堆块零拷贝移交给 String。
//
// 现有 string 测试要么用 extern free 释放自己造的块，要么用 join/concat 得到
// 堆上的 String，从不走 adopt。adopt 是唯一"接管外部块"的入口，也是唯一把
// std.memory 的块交回 std.io.free_string 释放的路径；这里钉住三条约定：
// 1. adopt 不复制、不写终止符，字节就是块里的字节；
// 2. 结果 String 是块的唯一拥有者：所有权查询认得它，free_string 释放返回 0；
// 3. 同一个 String 二次释放必须被拒（返回 1），空形状（null + 0 字节）不需要释放。

use std.io.free_string as free_string
use std.memory.alloc_bytes as alloc_bytes
use std.memory.block_is_owned as block_is_owned
use std.option.Option as Option
use std.string.adopt as adopt
use std.string.String.{len, byte_at, cell}

fn check_int(actual: Int, expected: Int) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

/// 读出第 index 个字节；越界给 -1，让断言能看见"不存在"。
fn byte_value(text: String, index: Int) -> Int {
    return match text.byte_at(index) {
        Option.Some(value) => value,
        Option.None => 0 - 1,
    }
}

/// 堆块 "hello" 移交给 String：长度/字节/所有权/释放/二次拒绝都要对。
fn heap_status() -> Int {
    let block: *mut U8 = alloc_bytes(5)
    if block == none {
        return 1
    }
    // 写入 "hello"（104/101/108/108/111），不经任何 String 构造函数。
    unsafe {
        *block = 104;
        let second: *mut U8 = block + 1;
        *second = 101;
        let third: *mut U8 = block + 2;
        *third = 108;
        let fourth: *mut U8 = block + 3;
        *fourth = 108;
        let fifth: *mut U8 = block + 4;
        *fifth = 111;
    }
    let text: String = adopt(block, 5)
    var failed = check_int(len(text), 5)
    failed = failed + check_int(byte_value(text, 0), 104)
    failed = failed + check_int(byte_value(text, 4), 111)
    failed = failed + check_int(byte_value(text, 5), 0 - 1)
    // 块的所有权已经交给 String：内存层必须认这个块仍被本进程拥有。
    failed = failed + check_int(block_is_owned(cell(text) as *mut U8), 1)
    failed = failed + check_int(free_string(text), 0)
    // 同一个 String 二次释放：块已不在拥有表里，必须被拒而不是二次 free。
    failed = failed + check_int(free_string(text), 1)
    // 原块指针已经悬空，但所有权查询仍应安全地回答"不是活块"。
    failed = failed + check_int(block_is_owned(block), 0)
    return failed
}

/// 空形状：null 块 + 0 字节是合法的空串（no_string 的形状），无需释放；
/// 对照字面量空串指向只读区，free_string 必须拒绝。
fn empty_status() -> Int {
    let empty_block: *mut U8 = none
    let text: String = adopt(empty_block, 0)
    var failed = check_int(len(text), 0)
    failed = failed + check_int(byte_value(text, 0), 0 - 1)
    failed = failed + check_int(free_string(text), 0)
    let literal: String = ""
    failed = failed + check_int(free_string(literal), 1)
    return failed
}

fn main() -> Int {
    return heap_status() + empty_status()
}
