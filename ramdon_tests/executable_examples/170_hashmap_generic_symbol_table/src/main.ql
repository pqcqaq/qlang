// `170_hashmap_generic_symbol_table`: Stage B 自举前端缺口 —— 泛型
// `std.hashmap.HashMap[K, V]` 的符号表用法。示例本身就是一个最小符号表：
// 120 个名字映射到它们的类型标签。
//
// 语言今天没有 trait bound，所以泛型容器把「键怎么哈希、怎么比较、资源谁释放」
// 做成调用方传进来的函数值（hook）：
// - hash_key / keys_equal：String 键用包内 `hash_string` / `string_equals`；
// - release_key / release_value：String 是堆字节且没有 `impl Drop`，容器自己
//   无法回收，插入时所有权交给表，覆盖/删除/clear/free 时由钩子释放——
//   这里包一层 `std.io.free_string`。
//
// 覆盖的语义：
// - 空表：len/is_empty/is_valid、查不到、删不掉；
// - 120 个生成名字连续 insert（容量 4 -> 128，多次扩容），insert 返回 0 = 新键；
// - get 返回 *V 借用指针：查完释放调用方自己的临时键；
// - 覆盖返回 1，旧值由 release_value 回收；remove 返回 Option[V]，键由
//   release_key 回收，值所有权回到调用方；
// - 删后重插复用墓碑（tombstones 归零）、不存在的键查询/删除；
// - 按槽位遍历：live 数等于 len，gone 数等于 tombstones；
// - clear 清空但表仍可用，free 释放三块原始内存。
//
// 退出码：42 = 通过；11..33 是第一个失败断言的编号。

use std.hashmap.HashMap as HashMap
use std.hashmap.hash_string as hash_string
use std.hashmap.string_equals as string_equals
use std.io.free_string as free_string
use std.option.Option as Option
use std.string.String.{cell, concat}
use std.strconv.format_int as format_int

const STATUS_OK: Int = 42

/// 键哈希 hook：直接复用包的字节哈希。
fn text_hash(text: String) -> Int {
    return hash_string(text)
}

/// 键比较 hook：按字节内容比较。
fn text_equal(left: String, right: String) -> Bool {
    return string_equals(left, right)
}

/// 键释放 hook：表接管所有权，覆盖/删除/clear/free 时由它回收堆字节。
fn release_text(text: String) -> Int {
    return free_string(text)
}

/// 值释放 hook：值同样是堆字符串，回收方式与键一致。
fn release_text_value(value: String) -> Int {
    return free_string(value)
}

fn expect_int(actual: Int, expected: Int, code: Int) -> Int {
    if actual == expected {
        return 0
    }
    return code
}

fn expect_bool(actual: Bool, expected: Bool, code: Int) -> Int {
    if actual == expected {
        return 0
    }
    return code
}

/// 只保留第一个失败码，这样退出码能定位到具体断言。
fn note_failure(current: Int, code: Int) -> Int {
    if code != 0 {
        if current == 0 {
            return code
        }
    }
    return current
}

fn value_of(actual: Option[String], fallback: Int) -> Int {
    return match actual {
        Option.Some(value) => free_value(value),
        Option.None => fallback,
    }
}

/// 释放 remove 交回的值并返回 0，便于断言计数。
fn free_value(value: String) -> Int {
    return free_string(value)
}

fn name_of(index: Int) -> String {
    return concat("sym-", format_int(index))
}

fn type_of(index: Int) -> String {
    return concat("type-", format_int(index % 7))
}

fn run() -> Int {
    var failure: Int = 0
    var table: HashMap[String, String] = HashMap.new(4, text_hash, text_equal, release_text, release_text_value)
    failure = note_failure(failure, expect_bool(table.is_valid(), true, 11))
    failure = note_failure(failure, expect_int(table.len(), 0, 12))
    failure = note_failure(failure, expect_bool(table.is_empty(), true, 13))
    failure = note_failure(failure, expect_bool(table.contains("absent"), false, 14))

    // 120 个生成名字：insert 接管键与值的所有权。
    var index: Int = 0
    while index < 120 {
        let key: String = name_of(index)
        let value: String = type_of(index)
        failure = note_failure(failure, expect_int(table.insert(key, value), 0, 15))
        index = index + 1
    }
    failure = note_failure(failure, expect_int(table.len(), 120, 16))
    failure = note_failure(failure, expect_bool(table.is_empty(), false, 17))

    // get 借用临时键：查完由调用方释放自己的 String。
    var lookups: Int = 0
    index = 0
    while index < 120 {
        let probe: String = name_of(index)
        let slot: *mut String = table.get(probe)
        let missing: *mut String = none
        if slot == missing {
            failure = note_failure(failure, 18)
        } else {
            lookups = lookups + 1
        }
        failure = note_failure(failure, expect_bool(table.contains(probe), true, 19))
        let released: Int = free_string(probe)
        index = index + 1
    }
    failure = note_failure(failure, expect_int(lookups, 120, 20))

    // 覆盖：旧值由 release_value 回收，状态 1。
    let cover_key: String = name_of(3)
    let cover_value: String = concat("replaced-", format_int(3))
    failure = note_failure(failure, expect_int(table.insert(cover_key, cover_value), 1, 21))

    // remove：键由 release_key 回收，值所有权回到调用方（这里立即释放）。
    let drop_key: String = name_of(5)
    let drop_probe: String = name_of(5)
    let removed: Option[String] = table.remove(drop_key)
    failure = note_failure(failure, expect_int(value_of(removed, 0 - 1), 0, 22))
    failure = note_failure(failure, expect_int(table.len(), 119, 23))
    failure = note_failure(failure, expect_int(table.tombstones(), 1, 24))
    let released_probe: Int = free_string(drop_probe)

    // 不存在的键：get 返回 none，contains false，remove 返回 None。
    let absent: String = name_of(500)
    let absent_slot: *mut String = table.get(absent)
    let no_slot: *mut String = none
    failure = note_failure(failure, expect_bool(absent_slot == no_slot, true, 25))
    failure = note_failure(failure, expect_int(value_of(table.remove(absent), 0 - 2), 0 - 2, 26))
    let released_absent: Int = free_string(absent)

    // 删后重插复用墓碑。
    let again: String = name_of(5)
    let again_value: String = type_of(5)
    failure = note_failure(failure, expect_int(table.insert(again, again_value), 0, 27))
    failure = note_failure(failure, expect_int(table.tombstones(), 0, 28))
    failure = note_failure(failure, expect_int(table.len(), 120, 29))

    // 按槽位遍历：live 数等于 len，gone 归零。
    var live: Int = 0
    var gone: Int = 0
    index = 0
    while index < table.capacity() {
        let tag: Int = table.slot_tag(index)
        if tag == 1 {
            live = live + 1
            let key_slot: *mut String = table.slot_key_pointer(index)
            let value_slot: *mut String = table.slot_value_pointer(index)
            let no_key: *mut String = none
            let no_value: *mut String = none
            if key_slot == no_key {
                failure = note_failure(failure, 30)
            }
            if value_slot == no_value {
                failure = note_failure(failure, 31)
            }
        }
        if tag == 2 {
            gone = gone + 1
        }
        index = index + 1
    }
    failure = note_failure(failure, expect_int(live, 120, 32))
    failure = note_failure(failure, expect_int(gone, 0, 33))

    failure = note_failure(failure, expect_int(table.clear(), 0, 34))
    failure = note_failure(failure, expect_int(table.len(), 0, 35))
    failure = note_failure(failure, expect_int(table.tombstones(), 0, 36))
    failure = note_failure(failure, expect_bool(table.is_valid(), true, 37))
    failure = note_failure(failure, expect_int(table.free(), 0, 38))
    return failure
}

fn main() -> Int {
    let failure: Int = run()
    if failure != 0 {
        return failure
    }
    return STATUS_OK
}
