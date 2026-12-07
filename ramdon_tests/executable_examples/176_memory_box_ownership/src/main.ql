use std.memory.Box as Box
use std.memory.block_is_owned as block_is_owned
use std.memory.box_free as box_free
use std.memory.box_get as box_get
use std.memory.box_new as box_new
use std.memory.box_release as box_release
use std.memory.box_set as box_set
use std.memory.box_take as box_take
use std.memory.box_take_default as box_take_default

// 项目示例：`std.memory.Box[T]` 的所有权契约跨包可用。
//
// 带 `Drop` 的 `Leaf` 把每次析构编码进调用方的 `log`（新值 = log*100 + stamp），
// 所以每个阶段都能用整数断言"恰好析构一次 / 旧值先析构 / 搬出后不再析构"。
// `block_is_owned` 直接走 Win32 `HeapValidate`：块归还前必须是 1、归还后必须是 0，
// 整个 get/set/take/free 序列跑完进程仍存活（崩溃会拿不到退出码）。
// 全部通过时安静退出 42；任一契约不成立返回 10..17 区间的具体代码。
struct Leaf {
    sink: *mut Int,
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        let slot: *mut Int = self.sink
        let recorded: Int = unsafe { *slot }
        unsafe { *slot = recorded * 100 + self.stamp }
        return
    }
}

fn leaf(sink: *mut Int, stamp: Int) -> Leaf {
    let made: Leaf = Leaf { sink: sink, stamp: stamp }
    return made
}

/// 让传进来的值在函数返回时恰好析构一次。
fn discard(value: Leaf) -> Int {
    return 0
}

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    // 1) 借用：`box_get` 只给指针，读到的就是槽位本身（不产生第二个所有者）。
    let borrowed_box: Box[Leaf] = box_new(leaf(sink, 1))
    let borrowed: *mut Leaf = box_get(borrowed_box)
    let stamp: Int = unsafe { (*borrowed).stamp }
    let alive: Int = block_is_owned(unsafe { borrowed as *mut U8 })
    let freed: Int = box_free(borrowed_box)
    let dead: Int = block_is_owned(unsafe { borrowed as *mut U8 })
    if stamp != 1 { return 10 }
    if alive != 1 { return 11 }
    if freed != 0 { return 12 }
    if dead != 0 { return 13 }
    if log != 1 { return 14 }
    // 2) 覆盖：旧叶在 set 内析构（102），新叶在 free 时析构（10203）。
    let set_box: Box[Leaf] = box_new(leaf(sink, 2))
    let written: Int = box_set(set_box, leaf(sink, 3))
    let after_set: *mut Leaf = box_get(set_box)
    let after_stamp: Int = unsafe { (*after_set).stamp }
    let set_freed: Int = box_free(set_box)
    if written != 0 { return 15 }
    if after_stamp != 3 { return 16 }
    if set_freed != 0 { return 17 }
    if log != 10203 { return 18 }
    // 3) 搬出：载荷所有权交给返回值、空块归还；对失效的 Box 再 free 被拒绝。
    let take_box: Box[Leaf] = box_new(leaf(sink, 4))
    let take_raw: *mut Leaf = box_get(take_box)
    let taken: Leaf = box_take(take_box)
    let take_alive: Int = block_is_owned(unsafe { take_raw as *mut U8 })
    let second_free: Int = box_free(take_box)
    let taken_stamp: Int = taken.stamp
    let dropped_once: Int = discard(taken)
    if taken_stamp != 4 { return 19 }
    if take_alive != 0 { return 20 }
    if second_free != 1 { return 21 }
    if dropped_once != 0 { return 22 }
    if log != 1020304 { return 23 }
    // 4) 换回：take_default 把旧值交给调用方、fallback 写回并仍归 Box 所有。
    let swap_box: Box[Leaf] = box_new(leaf(sink, 5))
    let old: Leaf = box_take_default(swap_box, leaf(sink, 6))
    let old_stamp: Int = old.stamp
    let swap_freed: Int = box_free(swap_box)
    let old_dropped: Int = discard(old)
    if old_stamp != 5 { return 24 }
    if swap_freed != 0 { return 25 }
    if old_dropped != 0 { return 26 }
    if log != 10203040605 { return 27 }
    // 5) 旧名 `box_release` 现在是 `box_free` 的等价入口（析构一次 + 闸门）。
    let alias_box: Box[Leaf] = box_new(leaf(sink, 7))
    let alias_freed: Int = box_release(alias_box)
    let alias_twice: Int = box_release(alias_box)
    if alias_freed != 0 { return 28 }
    if alias_twice != 1 { return 29 }
    if log != 1020304060507 { return 30 }
    return 42
}
