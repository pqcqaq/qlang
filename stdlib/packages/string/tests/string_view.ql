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
use std.string.StringView.{len, is_empty, pointer, byte_at, split_count, copy, order, starts_with, ends_with, index_of, last_index_of, contains, find, find_from, rfind, index_of_byte, slice, trim, trim_start, trim_end}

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

// --- 词法面：视图上的偏移查询与只读切片 -------------------------------------
//
// 扫描器拿到的就是视图：`find` 系列给 `Int` 偏移（未命中 `-1`），`slice` /
// `trim*` 给同一块内存上的子视图。下面逐条证明它们与自由函数同值、不改内存、
// 且链式切词不复制任何字节。

fn lexer_view_status() -> Int {
    // 字节：0-1 两个空格，2-4 "let"，6-10 "value"，12 "="，14-15 "42"，
    // 17-18 "//"，20-23 "note"，24-25 两个空格；共 26 字节。
    let text: StringView = "  let value = 42 // note  ".view()
    let trimmed = text.trim()
    let statuses = sum_statuses([
        check_int(text.find("value".view()), 6),
        check_int(text.find_from(" ".view(), 3), 5),
        check_int(text.rfind(" ".view()), 25),
        check_int(text.index_of_byte(32), 0),
        check_int(text.index_of_byte(101), 3),
        check_int(text.find("missing".view()), 0 - 1),
        check_int(text.find("".view()), 0),
        check_int(text.rfind("".view()), text.len()),
        check_int(text.index_of_byte(300), 0 - 1),
        check_int(text.find("let value = 42 // note  extra".view()), 0 - 1),
        check_int(trimmed.len(), 22),
        check_text(trimmed.slice(4, 5).copy(), "value"),
        check_int(text.trim_start().len(), 24),
        check_int(text.trim_end().len(), 24),
        check_int(text.trim_end().trim().len(), 22),
    ])
    let empty: StringView = text.slice(0, 0)
    let empties = sum_statuses([
        check_bool(empty.is_empty(), true),
        check_int(empty.find("".view()), 0),
        check_int(empty.find("a".view()), 0 - 1),
        check_int(empty.rfind("".view()), 0),
        check_int(empty.rfind("a".view()), 0 - 1),
        check_int(empty.index_of_byte(97), 0 - 1),
        check_int(empty.trim().len(), 0),
        check_int(text.slice(text.len(), 0).len(), 0),
    ])
    // 视图借用源块：写穿原 `String`，切出来的子视图跟着看到新字节。
    var heap: String = "x y z".concat("")
    let window: StringView = heap.view()
    let piece: StringView = window.slice(2, 1)
    let wrote = heap.set_byte(2, 65)
    let aliased = sum_statuses([
        check_bool(wrote, true),
        expect_some(piece.byte_at(0), 65),
        check_text(window.trim().copy(), "x A z"),
    ])
    return statuses + empties + aliased
}

fn main() -> Int {
    return heap_status() + literal_status() + holder_status() + variant_status() + copy_status() + aliasing_status() + lexer_view_status()
}
