// `162_hashmap_string_keys`: Stage B 自举前端缺口 —— `std.hashmap.MapStrInt`
// 的字节键符号表。前面的示例都不需要「String 键」，编译器自举到词法/符号表
// 阶段之后必须有这种容器；这里验证它的完整语义：
//
// - 空表：len/is_empty、查不到、删不掉都按约定返回；
// - 1000 个生成名字连续 insert（从容量 2 开始，逼出多次扩容 + arena 重新分配），
//   每个名字的身份是「字节内容」，与调用方 String 的存储位置无关；
// - insert 返回 `Ok(true)` = 新键，`Ok(false)` = 覆盖旧值；
// - 值覆盖、删除（墓碑）、删后重插、删除不存在的键；
// - 调用方把 key 塞进表后立刻 `free_string`，表仍能查到 —— 这是契约：insert
//   把字节拷进表自己的 arena，调用方随时可以释放自己的 String；
// - 插入后改写调用方缓冲，表里的旧值不受影响（证明拷贝而不是借用）；
// - 长 key（超过初始 arena）与空 key 的边界。
//
// 退出码：42 = 通过；11..30 是第一个失败断言的编号；`?` 传播的错误码统一
// 100 - code。

use std.hashmap.MapError as MapError
use std.hashmap.MapStrInt as MapStrInt
use std.io.free_string as free_string
use std.option.Option as Option
use std.result.Result as Result
use std.string.String.{concat, set_byte}
use std.strconv.format_int as format_int

const STATUS_OK: Int = 42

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

fn value_of(actual: Option[Int], fallback: Int) -> Int {
    return match actual {
        Option.Some(inner) => inner,
        Option.None => fallback,
    }
}

/// `Ok(true)` = 新键，`Ok(false)` = 覆盖，`Err` = 复用一个失败码。
fn insert_code(result: Result[Bool, MapError], code: Int) -> Int {
    return match result {
        Result.Ok(was_new) => inserted_code(was_new, code),
        Result.Err(reason) => code + 1,
    }
}

fn inserted_code(was_new: Bool, code: Int) -> Int {
    if was_new {
        return 0
    }
    return code
}
fn overwrite_code(result: Result[Bool, MapError], code: Int) -> Int {
    return match result {
        Result.Ok(was_new) => overwritten_code(was_new, code),
        Result.Err(reason) => code + 1,
    }
}

/// 覆盖路径要求 `Ok(false)`：键已经存在、值被替换。
fn overwritten_code(was_new: Bool, code: Int) -> Int {
    if was_new {
        return code
    }
    return 0
}


fn name_of(index: Int) -> String {
    return concat("sym-", format_int(index))
}

fn empty_status() -> Int {
    let map: MapStrInt = MapStrInt.new(8)
    var failure: Int = 0
    failure = note_failure(failure, expect_int(map.len(), 0, 11))
    failure = note_failure(failure, expect_bool(map.is_empty(), true, 12))
    failure = note_failure(failure, expect_int(value_of(map.get("absent"), 0 - 1), 0 - 1, 13))
    failure = note_failure(failure, expect_bool(map.remove("absent"), false, 14))
    failure = note_failure(failure, insert_code(map.insert("only", 5), 15))
    let freed: Int = map.free()
    failure = note_failure(failure, expect_int(freed, 0, 16))
    return failure
}

fn insert_and_lookup_status() -> Int {
    var failure: Int = 0
    let map: MapStrInt = MapStrInt.new(2)
    var index: Int = 0
    while index < 1000 {
        let key: String = name_of(index)
        failure = note_failure(failure, insert_code(map.insert(key, index * 3 + 1), 16))
        // 表已经复制了字节，这里立刻释放调用方的 String 正是契约。
        let released: Int = free_string(key)
        index = index + 1
    }
    failure = note_failure(failure, expect_int(map.len(), 1000, 17))
    index = 0
    while index < 1000 {
        let key: String = name_of(index)
        failure = note_failure(failure, expect_int(value_of(map.get(key), 0 - 1), index * 3 + 1, 18))
        let released: Int = free_string(key)
        index = index + 1
    }
    index = 0
    while index < 1000 {
        let missing: String = concat("miss-", name_of(index))
        failure = note_failure(failure, expect_int(value_of(map.get(missing), 0 - 2), 0 - 2, 19))
        let released: Int = free_string(missing)
        index = index + 1
    }
    // 覆盖：每第 10 个键写一个新值，insert 必须报「不是新键」。
    index = 0
    while index < 1000 {
        if index / 10 * 10 == index {
            let key: String = name_of(index)
            failure = note_failure(failure, overwrite_code(map.insert(key, index * 3 + 500), 20))
            let released: Int = free_string(key)
        }
        index = index + 1
    }
    failure = note_failure(failure, expect_int(map.len(), 1000, 21))
    failure = note_failure(failure, expect_int(value_of(map.get(name_of(20)), 0 - 1), 560, 22))
    failure = note_failure(failure, expect_int(value_of(map.get(name_of(21)), 0 - 1), 64, 23))
    let freed: Int = map.free()
    failure = note_failure(failure, expect_int(freed, 0, 24))
    return failure
}

fn removal_status() -> Int {
    var failure: Int = 0
    let map: MapStrInt = MapStrInt.new(16)
    var index: Int = 0
    while index < 500 {
        let key: String = name_of(index)
        failure = note_failure(failure, insert_code(map.insert(key, index + 7), 31))
        let released: Int = free_string(key)
        index = index + 1
    }
    // 删掉前 250 个，留出墓碑；再读时这些键不能命中。
    index = 0
    while index < 250 {
        let key: String = name_of(index)
        failure = note_failure(failure, expect_bool(map.remove(key), true, 25))
        failure = note_failure(failure, expect_bool(map.remove(key), false, 26))
        let released: Int = free_string(key)
        index = index + 1
    }
    failure = note_failure(failure, expect_int(map.len(), 250, 27))
    index = 0
    while index < 250 {
        let key: String = name_of(index)
        failure = note_failure(failure, expect_int(value_of(map.get(key), 0 - 3), 0 - 3, 28))
        let released: Int = free_string(key)
        index = index + 1
    }
    // 删后重插：同一个键重新变成新键，值取新值。
    index = 0
    while index < 250 {
        let key: String = name_of(index)
        failure = note_failure(failure, insert_code(map.insert(key, index + 900), 29))
        let released: Int = free_string(key)
        index = index + 1
    }
    failure = note_failure(failure, expect_int(map.len(), 500, 30))
    failure = note_failure(failure, expect_int(value_of(map.get(name_of(0)), 0 - 1), 900, 32))
    failure = note_failure(failure, expect_int(value_of(map.get(name_of(499)), 0 - 1), 506, 33))
    let freed: Int = map.free()
    failure = note_failure(failure, expect_int(freed, 0, 34))
    return failure
}

fn key_copy_status() -> Int {
    var failure: Int = 0
    let map: MapStrInt = MapStrInt.new(4)
    let source: String = concat("al", "pha")
    failure = note_failure(failure, insert_code(map.insert(source, 77), 35))
    // 改调用方缓冲的第一个字节：表里的键是独立副本，不能跟着变。
    var changed: String = source
    let mutated: Bool = changed.set_byte(0, 98)
    failure = note_failure(failure, expect_int(value_of(map.get("alpha"), 0 - 1), 77, 36))
    failure = note_failure(failure, expect_int(value_of(map.get(source), 0 - 2), 0 - 2, 37))
    failure = note_failure(failure, expect_int(value_of(map.get("Zlpha"), 0 - 3), 0 - 3, 38))
    // 空键也是一个普通字节序列。
    failure = note_failure(failure, insert_code(map.insert("", 3), 39))
    failure = note_failure(failure, expect_int(value_of(map.get(""), 0 - 1), 3, 40))
    // 长键：超过初始 arena 容量，逼出 arena 的 realloc 路径。
    var long_key: String = concat("k-", "")
    var step: Int = 0
    while step < 40 {
        let previous: String = long_key
        long_key = concat(previous, "0123456789")
        let released: Int = free_string(previous)
        step = step + 1
    }
    failure = note_failure(failure, insert_code(map.insert(long_key, 404), 41))
    // 先查再释放，避免用过期的 String 视图去查（约定只保证「插入后」可释放）。
    failure = note_failure(failure, expect_int(value_of(map.get(long_key), 0 - 4), 404, 43))
    let released_long: Int = free_string(long_key)
    let freed: Int = map.free()
    failure = note_failure(failure, expect_int(freed, 0, 44))
    return failure
}

fn main() -> Int {
    var failure: Int = 0
    failure = note_failure(failure, empty_status())
    failure = note_failure(failure, insert_and_lookup_status())
    failure = note_failure(failure, removal_status())
    failure = note_failure(failure, key_copy_status())
    if failure != 0 {
        return failure
    }
    return STATUS_OK
}
