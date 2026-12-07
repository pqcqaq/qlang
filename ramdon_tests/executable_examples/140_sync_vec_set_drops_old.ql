// M6c1：`set` 覆盖槽位前必须析构旧值，且只析构一次。
//
// `Vec` 的元素按值存放在堆块里，`set` 直接写回槽位。M6c 之前那次写回不跑旧值
// 的析构器，元素一旦持有资源（这里用 `Owner` 的 counter 记账）就漏掉一次释放；
// 反过来如果写回前后各析构一次，同一份资源会释放两次。这个例子把 std.array.Vec
// 的 M6c1 方法体（`set` 写前落一个 `T` 局部、`free` 逐元素析构）抄成同包容器，
// 因为 executable example 是单文件、不能 import 包；同包实例化路径的析构器注册
// 正是本例子要盯的东西（跨包路径由 stdlib smoke 与 probes 覆盖）。
//
// counter 逐段校验：
//   1. push 两个元素后计数 0；
//   2. set(0, new)：旧值恰好析构一次（计数 1），len 不变；
//   3. free：剩余两个活元素各析构一次（计数 3），此后不再增长。
//
// 计数全部对上才返回 42。
extern "c" {
    fn realloc(block: *mut U8, bytes: Int) -> *mut U8
}

struct Owner {
    value: Int,
    counter: *mut Int,
}

impl Drop for Owner {
    fn drop(move self) -> Void {
        unsafe {
            *self.counter = *self.counter + 1
        }
        return
    }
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
            let raw: *mut U8 = realloc(none, sizeof(T) * capacity)
            store = raw as *mut T
            slots_now = capacity
        }
        return Vec { store: store, length: 0, slots: slots_now }
    }

    fn len(&self) -> Int {
        return self.length
    }

    fn push(var self, value: T) -> Void {
        if self.length >= self.slots {
            let wanted: Int = if self.slots < 4 {
                4
            } else {
                self.slots * 2
            }
            let grown_raw: *mut U8 = realloc(none, sizeof(T) * wanted)
            let grown: *mut T = grown_raw as *mut T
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
            self.store = grown
            self.slots = wanted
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

    // M6c1 形态：覆盖前先把旧值搬进 `T` 局部，让它在写回之前析构一次。
    fn set(var self, index: Int, value: T) -> Bool {
        if index < 0 {
            return false
        }
        if index >= self.length {
            return false
        }
        let slot: *mut T = unsafe {
            self.store + index
        }
        if true {
            let old: T = unsafe {
                *slot
            }
        }
        unsafe {
            *slot = value;
        }
        return true
    }

    // M6c1 形态：块里的位属于旧元素，长度清零前逐元素析构。
    fn clear(var self) -> Void {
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
        self.length = 0
        return
    }

    // M6c1 形态：块释放前逐元素析构，块释放后不再碰槽位。
    fn free(move self) -> Void {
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
        let empty: *mut T = none
        if self.store == empty {
            return
        }
        let raw: *mut U8 = self.store as *mut U8
        let _ = realloc(raw, 0)
        return
    }
}

fn main() -> Int {
    let block: *mut U8 = realloc(none, 8)
    let counter: *mut Int = unsafe { block as *mut Int }
    unsafe {
        *counter = 0
    }

    var values: Vec[Owner] = Vec.new(4)
    values.push(Owner { value: 1, counter: counter })
    values.push(Owner { value: 2, counter: counter })
    let before_set: Int = unsafe { *counter }
    if before_set != 0 {
        return 1
    }

    // 1. 覆盖第一个槽位：旧值（1）恰好析构一次。
    let landed: Bool = values.set(0, Owner { value: 30, counter: counter })
    let after_set: Int = unsafe { *counter }
    if !landed {
        return 2
    }
    if after_set != 1 {
        return 3
    }
    if values.len() != 2 {
        return 4
    }

    // 2. free：剩余两个活元素各析构一次，之后不再增长。
    values.free()
    let after_free: Int = unsafe { *counter }
    if after_free != 3 {
        return 5
    }
    let later: Int = unsafe { *counter }
    if later != 3 {
        return 6
    }
    return 42
}
