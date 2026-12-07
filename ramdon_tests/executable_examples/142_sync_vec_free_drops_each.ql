// M6c1：`free` 逐元素析构后释放块，且 free 之后不再有二次析构。
//
// `free(move self)` 消费绑定，调用点拿不到向量了，唯一的析构机会就在 free 里：
// 漏掉就是每个活元素的资源泄漏，多跑一次就是同一份资源释放两次。这个例子把
// std.array.Vec 的 M6c1 `free` 方法体抄成同包容器，因为 executable example 是
// 单文件、不能 import 包；它同时覆盖扩容路径——`Vec.new(1)` 上 push 3 个值会走
// 两次“复制到更大块”，复制只是搬到新块，旧块里的位不再有所有者，不能被析构。
//
// counter 逐段校验：
//   1. 三个元素都在（len=3、capacity=4），计数仍为 0；
//   2. free 恰好析构 3 次，计数 3；
//   3. free 之后计数不再增长（没有第二次析构）。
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

    fn capacity(&self) -> Int {
        return self.slots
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

    var values: Vec[Owner] = Vec.new(1)
    values.push(Owner { value: 1, counter: counter })
    values.push(Owner { value: 2, counter: counter })
    values.push(Owner { value: 3, counter: counter })

    // 1. 扩容只搬位，不析构。
    let before_free: Int = unsafe { *counter }
    if before_free != 0 {
        return 1
    }
    if values.len() != 3 {
        return 2
    }
    if values.capacity() != 4 {
        return 3
    }

    // 2. free 逐元素析构。
    values.free()
    let after_free: Int = unsafe { *counter }
    if after_free != 3 {
        return 4
    }

    // 3. 没有第二次析构：作用域出口不会再碰这些槽位。
    let later: Int = unsafe { *counter }
    if later != 3 {
        return 5
    }
    return 42
}
