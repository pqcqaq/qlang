package std.chan

// 有界通道（bounded channel），S4.0 ABI v1.3。
//
// `chan[T]` 是标准库泛型类型，不是语言内建类型：运行时只提供 qlrt_chan_* 的
// C-ABI，泛型方法体在消费方包实例化时以「复制函数体」的方式到达，因此这里
// 先写一层**非泛型的 pub 具体函数**把 extern 声明包起来——跨包桥接能转发
// 具体函数，但不能转发 extern 声明（同 std.array 的 vec_alloc 做法）。
//
// 语义：
// - capacity == 0 是**会合通道**：发送方阻塞到接收方取走元素；
// - capacity > 0 是有界环形缓冲，FIFO；缓冲满时发送方阻塞；
// - close 之后：缓冲里已有的元素仍可 recv，取空后 recv 返回 none；
// - 阻塞只发生在 fiber 上时 park，发生在根上下文时由运行时阻塞根上下文
//   （与 qlrt_task_park 的根上下文 trap 不同：main 阻塞在通道上是合法的）。
//
// 句柄不可复制（文档约定，语言没有仿射类型）：复制 `chan[T]` 会让两个句柄
// 指向同一底层对象，各自 close/free 会二次释放。只允许以 `move self` 传给
// free，或让一个绑定独占它。

use std.option.Option as Option

extern "c" {
    fn qlrt_chan_new(element_size: Int, capacity: Int) -> *mut U8
    fn qlrt_chan_send(channel: *mut U8, value: *const U8) -> Int
    fn qlrt_chan_recv(channel: *mut U8) -> *mut U8
    fn qlrt_chan_try_send(channel: *mut U8, value: *const U8) -> Int
    fn qlrt_chan_try_recv(channel: *mut U8) -> *mut U8
    fn qlrt_chan_close(channel: *mut U8) -> Void
    fn qlrt_chan_free(channel: *mut U8) -> Void
    fn qlrt_chan_capacity(channel: *mut U8) -> Int
    fn qlrt_chan_len(channel: *mut U8) -> Int
}

/// 创建通道并返回不透明句柄；`element_size` 必须是元素类型的 `sizeof`。
pub fn chan_new_raw(element_size: Int, capacity: Int) -> *mut U8 {
    return qlrt_chan_new(element_size, capacity)
}

/// 阻塞发送；返回 0 成功、1 通道已关闭。会阻塞到有空间/有接收者。
pub fn chan_send_raw(channel: *mut U8, value: *const U8) -> Int {
    return qlrt_chan_send(channel, value)
}

/// 阻塞接收；返回元素槽指针，`none` 表示通道已关闭且已取空。
pub fn chan_recv_raw(channel: *mut U8) -> *mut U8 {
    return qlrt_chan_recv(channel)
}

/// 非阻塞发送：0 成功、1 已关闭、2 当前不可发送（缓冲满/无接收者）。
pub fn chan_try_send_raw(channel: *mut U8, value: *const U8) -> Int {
    return qlrt_chan_try_send(channel, value)
}

/// 非阻塞接收：返回元素槽指针，`none` 表示当前没有可取的值。
pub fn chan_try_recv_raw(channel: *mut U8) -> *mut U8 {
    return qlrt_chan_try_recv(channel)
}

/// 关闭通道并唤醒全部等待者；幂等。缓冲里的元素仍可被 recv 取走。
pub fn chan_close_raw(channel: *mut U8) -> Void {
    qlrt_chan_close(channel)
}

/// 释放底层句柄；调用前必须已 close。
pub fn chan_free_raw(channel: *mut U8) -> Void {
    qlrt_chan_free(channel)
}

/// 通道容量（会合通道为 0）。
pub fn chan_capacity_raw(channel: *mut U8) -> Int {
    return qlrt_chan_capacity(channel)
}

/// 当前缓冲中的元素个数（会合通道恒为 0）。
pub fn chan_len_raw(channel: *mut U8) -> Int {
    return qlrt_chan_len(channel)
}

/// 有界通道。`T` 必须可按字节拷贝（无 Drop 语义）；跨线程传递受 §8 规则约束。
pub struct chan[T] {
    handle: *mut U8,
}

impl[T] chan[T] {
    /// `capacity == 0` 创建会合通道，`capacity > 0` 创建有界缓冲通道。
    pub fn new(capacity: Int) -> chan[T] {
        let raw: *mut U8 = chan_new_raw(sizeof(T), capacity)
        return chan { handle: raw }
    }

    /// 阻塞发送；`true` 已发送，`false` 通道已关闭（值被丢弃）。
    pub fn send(&self, value: T) -> Bool {
        let slot: *const T = unsafe {
            &value
        }
        let status: Int = chan_send_raw(self.handle, slot as *const U8)
        return status == 0
    }

    /// 阻塞接收；`none` 表示通道已关闭且已取空。
    pub fn recv(&self) -> Option[T] {
        let slot: *mut U8 = chan_recv_raw(self.handle)
        if slot == none {
            return Option.None
        }
        let element: *mut T = slot as *mut T
        return Option.Some(unsafe { *element })
    }

    /// 非阻塞发送：`none` 表示当前不可发送（缓冲满/无接收者）；
    /// `some(true)` 已发送，`some(false)` 通道已关闭。
    pub fn try_send(&self, value: T) -> Option[Bool] {
        let slot: *const T = unsafe {
            &value
        }
        let status: Int = chan_try_send_raw(self.handle, slot as *const U8)
        if status == 2 {
            return Option.None
        }
        return Option.Some(status == 0)
    }

    /// 非阻塞接收；`none` 表示当前没有可取的值（含已关闭且已取空）。
    pub fn try_recv(&self) -> Option[T] {
        let slot: *mut U8 = chan_try_recv_raw(self.handle)
        if slot == none {
            return Option.None
        }
        let element: *mut T = slot as *mut T
        return Option.Some(unsafe { *element })
    }

    /// 关闭通道并唤醒全部等待者；缓冲中的元素仍可继续 recv。幂等。
    ///
    /// 这里用 `&self` 而不是 `move self`：`free` 必须在 `close` 之后调用，
    /// 若 `close` 消费句柄，调用方就再也拿不到它去释放（语言没有析构）。
    pub fn close(&self) -> Void {
        chan_close_raw(self.handle)
    }

    /// 释放底层句柄；内部先 close 再 free，调用方不应再使用该绑定。
    pub fn free(move self) -> Void {
        chan_close_raw(self.handle)
        chan_free_raw(self.handle)
    }

    /// 通道容量（会合通道为 0）。
    pub fn capacity(&self) -> Int {
        return chan_capacity_raw(self.handle)
    }

    /// 当前缓冲中的元素个数（会合通道恒为 0）。
    pub fn len(&self) -> Int {
        return chan_len_raw(self.handle)
    }
}
