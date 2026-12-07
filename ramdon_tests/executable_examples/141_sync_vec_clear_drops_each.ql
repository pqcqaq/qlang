// M6c1：`clear` 保留容量，但必须逐元素析构，且之后复用槽位不得二次析构。
//
// 长度清零后旧槽位不再算“活元素”。若 clear 只把 length 写成 0，这块容量下次
// 被 push 复用时旧值的资源就永远漏掉；若 clear 逐元素析构后 free 又按旧长度
// 再析构一遍，同一份资源就释放两次。这个例子把 std.array.Vec 的 M6c1 方法体
// （`clear` / `free` 逐元素析构）抄成同包容器，因为 executable example 是单文件、
// 不能 import 包。
//
// counter 逐段校验：
//   1. push 3 个元素后 clear：恰好析构 3 次，len=0，capacity 原样保留；
//   2. 在同一块容量上 push 新值：旧槽位已无所有者，计数仍是 3；
//   3. 再 clear：新值析构一次（计数 4）；随后 free 空向量不再析构。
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
    values.push(Owner { value: 3, counter: counter })
    let capacity_before: Int = values.capacity()

    // 1. 逐元素析构，容量保留。
    values.clear()
    let after_clear: Int = unsafe { *counter }
    if after_clear != 3 {
        return 1
    }
    if values.len() != 0 {
        return 2
    }
    if values.capacity() != capacity_before {
        return 3
    }

    // 2. 复用容量：旧槽位不能再析构一次。
    values.push(Owner { value: 9, counter: counter })
    let after_reuse: Int = unsafe { *counter }
    if after_reuse != 3 {
        return 4
    }
    if values.len() != 1 {
        return 5
    }

    // 3. 再 clear 析构新值；free 空向量不再析构。
    values.clear()
    let after_second_clear: Int = unsafe { *counter }
    if after_second_clear != 4 {
        return 6
    }
    values.free()
    let after_free: Int = unsafe { *counter }
    if after_free != 4 {
        return 7
    }
    return 42
}
