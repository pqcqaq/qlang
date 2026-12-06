// `StringView` 的回归：只读视图不复制字节、不转移所有权，也打不开释放入口。
//
// 这个文件与 `smoke.ql` 放在一起，所以 `ql test stdlib` 会一起跑它。
// `main` 返回所有断言状态之和：0 表示全过，非 0 表示对应断言失败。
//
// 覆盖的形状：
// - 从堆上的 `String`（`concat` 的结果）取得视图，`pointer` 与 `String.cell`
//   是同一个指针，证明零拷贝；
// - 从字面量取得视图（`"literal".view()`）；
// - 从结构体字段、定长数组元素取得视图；
// - `*_view` 变体（`starts_with_view` / `index_of_view` / ...）接受视图参数；
// - `copy` 交出所有权（新块与源块内容相同、指针不同）；
// - 写穿原 `String` 后视图看到新字节，说明视图确实指向同一块内存。

use std.option.Option as Option
use std.string.String.{view, cell, len, concat, set_byte, starts_with_view, ends_with_view, index_of_view, last_index_of_view, contains_view, order_view}
use std.string.StringView as StringView
use std.string.StringView.{len, is_empty, pointer, byte_at, split_count, copy, order, starts_with, ends_with, index_of, last_index_of, contains}

pub struct Holder {
    text: String,
}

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

fn check_text(actual: String, expected: String) -> Int {
    if actual == expected {
        return 0
    }
    return 1
}

fn sum_statuses[N](statuses: [Int; N]) -> Int {
    var total = 0
    for status in statuses {
        total = total + status
    }
    return total
}

fn expect_some(actual: Option[Int], expected: Int) -> Int {
    return match actual {
        Option.Some(inner) => check_int(inner, expected),
        Option.None => 1,
    }
}

fn expect_none(actual: Option[Int]) -> Int {
    return match actual {
        Option.Some(inner) => 1,
        Option.None => 0,
    }
}

fn heap_status() -> Int {
    let heap: String = "abc".concat("def")
    let seen: StringView = heap.view()
    return sum_statuses([
        check_int(seen.len(), 6),
        check_bool(seen.is_empty(), false),
        check_bool(seen.pointer() == heap.cell(), true),
        expect_some(seen.byte_at(0), 97),
        expect_none(seen.byte_at(6)),
        expect_none(seen.byte_at(0 - 1)),
        check_bool(seen.order("abcdef".view()) == 0, true),
        check_bool(seen.starts_with("abc".view()), true),
        check_bool(seen.ends_with("def".view()), true),
        expect_some(seen.index_of("cd".view()), 2),
        expect_none(seen.index_of("zz".view())),
        expect_some(seen.last_index_of("c".view()), 2),
        check_bool(seen.contains("bcd".view()), true),
        check_int(seen.split_count("c".view()), 2),
    ])
}

fn literal_status() -> Int {
    let seen: StringView = "literal".view()
    return sum_statuses([
        check_int(seen.len(), 7),
        expect_some(seen.byte_at(1), 105),
        check_bool(seen.starts_with("lit".view()), true),
        expect_some(seen.index_of("era".view()), 3),
    ])
}

fn holder_status() -> Int {
    let holder: Holder = Holder { text: "hello world" }
    let seen: StringView = holder.text.view()
    let slots: [String; 2] = ["first", "second"]
    let slot: StringView = slots[1].view()
    return sum_statuses([
        check_int(seen.len(), 11),
        check_bool(seen.contains("lo wo".view()), true),
        check_int(slot.len(), 6),
        check_bool(slot.starts_with("sec".view()), true),
        check_int("plain".view().len(), 5),
    ])
}

fn variant_status() -> Int {
    let heap: String = "a-b-c".concat("")
    return sum_statuses([
        check_bool(heap.starts_with_view("a-".view()), true),
        check_bool(heap.ends_with_view("-c".view()), true),
        expect_some(heap.index_of_view("-b".view()), 1),
        expect_none(heap.index_of_view("zz".view())),
        expect_some(heap.last_index_of_view("-".view()), 3),
        check_bool(heap.contains_view("b-c".view()), true),
        check_int(heap.order_view("a-b-c".view()), 0),
    ])
}

fn copy_status() -> Int {
    let heap: String = "copy me".concat("")
    let seen: StringView = heap.view()
    let copied: String = seen.copy()
    var distinct = false
    if copied.cell() == heap.cell() {
        distinct = true
    }
    return sum_statuses([
        check_text(copied, heap),
        check_int(copied.len(), 7),
        check_bool(distinct, false),
    ])
}

fn aliasing_status() -> Int {
    var text: String = "abc".concat("")
    let seen: StringView = text.view()
    text.set_byte(1, 90)
    return sum_statuses([
        expect_some(seen.byte_at(1), 90),
        check_text(seen.copy(), "aZc"),
    ])
}

fn main() -> Int {
    return heap_status() + literal_status() + holder_status() + variant_status() + copy_status() + aliasing_status()
}
