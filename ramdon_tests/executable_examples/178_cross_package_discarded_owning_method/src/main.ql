use std.array.Vec as Vec
use std.option.Option as Option

// 项目示例：跨包方法的返回值在丢弃点析构（M6b1.5）。
//
// `std.array.Vec.pop` 的接收者是 `var self`（就地借用）并且方法体先从
// `self.store` 里把元素取出来、再把长度减一交给调用方；返回值是接收者存储里
// 的那一份，不是调用方仍持有的副本。它的方法体在消费者模块里是 bridge 复制的
// 文本（`Vec` 的声明是 `extern struct` 复制），MIR 不能靠形状分析判断
// `return Option.Some(unsafe { *slot })` 是本处新建，因此跨包桥接方法在
// 就地借用接收者上统一按「新所有者」处理：`v.pop();` 丢弃的结果必须析构一次。
//
// `Leaf` 的析构把每次析构编码进调用方的 `log`（新值 = log*100 + stamp）。
// 丢弃 `pop` 的结果后 `v` 已空，`clear` / `free` 不再析构任何元素，所以
// 全部行为正确时 `log == 1`（泄漏时为 0）。`main` 返回 `log`：泄漏时进程退出
// 0，正确时退出 1，让这条用例直接以退出码暴露泄漏。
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

fn main() -> Int {
    var log: Int = 0
    let sink: *mut Int = unsafe { &log }
    var v: Vec[Leaf] = Vec.new(2)
    v.push(leaf(sink, 1))
    // 语句位置直接丢弃 `pop` 的返回值：`Leaf` 的所有者只在这一处析构一次。
    v.pop()
    let after_pop: Int = v.len()
    if after_pop != 0 { return 10 }
    v.clear()
    v.free()
    return log
}
