// M6d：`Vec.push` 扩容把元素 move 进新块之后必须释放旧块。
//
// 旧实现只把 `store`/`slots` 指向更大的新块，从不释放旧块：每跨过一次容量
// 翻倍就永久泄漏一个旧 buffer（dropprobe 探针 a16：扩容后旧块仍然
// `block_is_owned` = 1，取回旧指针的 `old_still_live` 为 1）。修法是在元素
// 搬完之后调用 `vec_release(previous)`：元素所有权已经在 move 中转移，旧块
// 只剩裸 buffer，释放它不析构任何元素。
//
// 这个例子把 std.array.Vec 的扩容方法体抄成同包容器（executable example 是
// 单文件、不能 import 包），并用与 std.memory 同一份 Win32 所有权闸门
// （`HeapValidate(GetProcessHeap(), 0, block)`）直接观察旧块：
//   1. 1000 次 push 跨 9 次扩容（4/8/16/32/64/128/256/512/1024）。每跨一步，
//      扩容前旧块 owned = 1、扩容后 owned = 0（旧块已释放，不再泄漏；修复前
//      这条恒为 1，是第一个失败的断言）；
//   2. 每次 push 后 len 正确、扩容后 capacity 正确；1000 次之后 len=1000、
//      capacity=1024，且 0..1000 逐位读回 push 进去的下标（move 没有丢元素、
//      没有错位）；
//   3. 这里元素是 Int、没有析构器，所以本例子只盯 buffer 生命周期；"扩容不
//      析构元素" 由同目录 142（Owner + counter）覆盖，std.array 的 smoke 用
//      std.memory 的同一闸门覆盖包内实例化路径；
//   4. `free` 之后容量块 owned = 0；进程继续活着，再 alloc/release 一次仍
//      成功，说明 UCRT 堆没有被这 9 次旧块释放弄坏。
//
// 任一断言失败都返回一个不同的非 42 退出码。

extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
    fn free(block: *mut U8)
    fn GetProcessHeap() -> *mut U8
    fn HeapValidate(heap: *mut U8, flags: Int, block: *const U8) -> Int
}

/// 与 `std.memory.block_is_owned` 同一实现：1 = 本进程堆的存活块。
fn block_is_owned(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    let heap: *mut U8 = GetProcessHeap()
    return HeapValidate(heap, 0, block)
}

/// 与 `std.array.vec_alloc` 同一实现。
fn vec_alloc(bytes: Int) -> *mut U8 {
    let empty: *mut U8 = none
    return realloc(empty, bytes)
}

/// 与 `std.array.vec_release` 同一实现：查不出存活块就拒绝，否则 free。
fn vec_release(block: *mut U8) -> Int {
    let empty: *mut U8 = none
    if block == empty {
        return 0
    }
    let owned: Int = block_is_owned(block)
    if owned == 0 {
        return 1
    }
    free(block)
    return 0
}

struct Vec[T] {
    store: *mut T,
    length: Int,
    slots: Int,
}

impl[T] Vec[T] {
    fn new(capacity: Int) -> Vec[T] {
        var store: *mut T = none
        var slots_now: Int = 0
        if capacity > 0 {
            let raw: *mut U8 = vec_alloc(sizeof(T) * capacity)
            store = raw as *mut T
            slots_now = capacity
        }
        return Vec { store: store, length: 0, slots: slots_now }
    }

    fn len(&self) -> Int {
        return self.length
    }

    fn capacity(&self) -> Int {
        return self.slots
    }

    fn get(&self, index: Int) -> *mut T {
        let empty: *mut T = none
        if index < 0 {
            return empty
        }
        if index >= self.length {
            return empty
        }
        let slot: *mut T = unsafe {
            self.store + index
        }
        return slot
    }

    fn push(var self, value: T) -> Void {
        if self.length >= self.slots {
            let wanted: Int = if self.slots < 4 {
                4
            } else {
                self.slots * 2
            }
            let raw: *mut U8 = vec_alloc(sizeof(T) * wanted)
            let grown: *mut T = raw as *mut T
            var index: Int = 0
            while index < self.length {
                let source_slot: *mut T = unsafe {
                    self.store + index
                }
                let destination_slot: *mut T = unsafe {
                    grown + index
                }
                let element: T = unsafe {
                    *source_slot
                }
                unsafe {
                    *destination_slot = element;
                }
                index = index + 1
            }
            let previous: *mut U8 = self.store as *mut U8
            self.store = grown
            self.slots = wanted
            // 元素已经 move 到新块，旧块只是裸 buffer：只释放内存，不析构元素。
            // `previous` 在容量为 0 时是 none，`vec_release` 对空指针返回 0。
            vec_release(previous)
        }
        let slot: *mut T = unsafe {
            self.store + self.length
        }
        unsafe {
            *slot = value;
        }
        self.length = self.length + 1
        return
    }

    fn free(move self) -> Void {
        let empty: *mut T = none
        if self.store == empty {
            return
        }
        var index: Int = 0
        while index < self.length {
            let slot: *mut T = unsafe {
                self.store + index
            }
            if true {
                let element: T = unsafe {
                    *slot
                }
            }
            index = index + 1
        }
        let raw: *mut U8 = self.store as *mut U8
        vec_release(raw)
        return
    }
}

fn main() -> Int {
    var values: Vec[Int] = Vec.new(0)
    var index: Int = 0
    var growths: Int = 0
    while index < 1000 {
        let before_len: Int = values.len()
        let before_capacity: Int = values.capacity()
        var previous: *mut U8 = none
        var previous_owned: Int = 0
        if before_len > 0 {
            let first: *mut Int = values.get(0)
            previous = first as *mut U8
            previous_owned = block_is_owned(previous)
        }
        values.push(index)
        let after_len: Int = values.len()
        let after_capacity: Int = values.capacity()
        if after_len != before_len + 1 {
            return 1
        }
        if before_len > 0 {
            // 扩容前旧块必须是活的，否则下面对旧块的检查没有意义。
            if previous_owned != 1 {
                return 2
            }
        }
        if after_capacity != before_capacity {
            growths = growths + 1
            if before_len > 0 {
                // 元素搬完之后旧块必须已释放（旧实现在这里恒为 1：泄漏）。
                if block_is_owned(previous) != 0 {
                    return 3
                }
            }
            if before_capacity == 0 {
                if after_capacity != 4 {
                    return 4
                }
            } else {
                if after_capacity != before_capacity * 2 {
                    return 5
                }
            }
        }
        index = index + 1
    }
    if values.len() != 1000 {
        return 6
    }
    if values.capacity() != 1024 {
        return 7
    }
    if growths != 9 {
        return 8
    }
    // move 不丢元素、不错位：0..1000 每个位置都读回 push 进去的下标。
    var read: Int = 0
    while read < 1000 {
        let slot: *mut Int = values.get(read)
        let stored: Int = unsafe { *slot }
        if stored != read {
            return 9
        }
        read = read + 1
    }
    let last_slot: *mut Int = values.get(0)
    let last_block: *mut U8 = last_slot as *mut U8
    if block_is_owned(last_block) != 1 {
        return 10
    }
    values.free()
    // free 之后容量块必须已释放，且堆仍可 alloc/release（进程没有坏在堆里）。
    if block_is_owned(last_block) != 0 {
        return 11
    }
    let probe: *mut U8 = vec_alloc(16)
    if block_is_owned(probe) != 1 {
        return 12
    }
    if vec_release(probe) != 0 {
        return 13
    }
    return 42
}
