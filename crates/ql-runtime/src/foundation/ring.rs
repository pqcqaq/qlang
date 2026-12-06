//! 固定容量就绪队列：裸机调度器里"按 spawn 顺序运行"的最小 FIFO。
//!
//! 只存 `u16` 索引（指向静态任务表），不存指针、不分配。容量在编译期由
//! `const N` 决定，push 满了返回 `false` 由调用方 fail-closed 处理。
//!
//! 不变量：
//! - `head` 是下一个待弹出位置，`len` 是有效元素数，`len <= N`；
//! - 逻辑顺序 = `(head + k) % N`，k 从 0 到 `len - 1`；
//! - `pop_front` 与 `push_back` 环形推进，元素从不移动（`remove` 例外，它保持顺序）。

/// 固定容量 FIFO 队列。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ReadyRing<const N: usize> {
    buf: [u16; N],
    head: usize,
    len: usize,
}

impl<const N: usize> ReadyRing<N> {
    /// 建一个空队列。``N`` 至少为 1。
    pub(crate) const fn new() -> Self {
        assert!(N >= 1, "就绪队列容量必须大于 0");
        Self {
            buf: [0; N],
            head: 0,
            len: 0,
        }
    }

    /// 当前元素数。
    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    /// 是否为空。
    pub(crate) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// 是否已满。
    pub(crate) const fn is_full(&self) -> bool {
        self.len == N
    }

    /// 容量上限。
    pub(crate) const fn capacity(&self) -> usize {
        N
    }

    /// 追加到队尾；队列满时返回 `false`，不覆盖旧元素（fail-closed）。
    pub(crate) fn push_back(&mut self, value: u16) -> bool {
        if self.is_full() {
            return false;
        }
        let tail = (self.head + self.len) % N;
        self.buf[tail] = value;
        self.len += 1;
        true
    }

    /// 弹出队首。
    pub(crate) fn pop_front(&mut self) -> Option<u16> {
        if self.len == 0 {
            return None;
        }
        let value = self.buf[self.head];
        self.head = (self.head + 1) % N;
        self.len -= 1;
        Some(value)
    }

    /// 丢弃全部元素。
    pub(crate) fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// 移除第一个等于 `value` 的元素，保持其余元素顺序；返回是否找到。
    ///
    /// 作用域/回收路径需要"精确摘除某个任务"，而不是弹出队首。
    pub(crate) fn remove(&mut self, value: u16) -> bool {
        let mut offset = 0;
        while offset < self.len {
            let index = (self.head + offset) % N;
            if self.buf[index] == value {
                // 把后面的元素逐个前移一格，保持 FIFO 顺序（N 很小，线性移动可接受）。
                let mut cursor = offset;
                while cursor + 1 < self.len {
                    let next = (self.head + cursor + 1) % N;
                    self.buf[(self.head + cursor) % N] = self.buf[next];
                    cursor += 1;
                }
                self.len -= 1;
                return true;
            }
            offset += 1;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifo_order_is_preserved() {
        let mut ring = ReadyRing::<4>::new();
        assert!(ring.push_back(1));
        assert!(ring.push_back(2));
        assert!(ring.push_back(3));
        assert_eq!(ring.pop_front(), Some(1));
        assert_eq!(ring.pop_front(), Some(2));
        assert_eq!(ring.pop_front(), Some(3));
        assert_eq!(ring.pop_front(), None);
        assert!(ring.is_empty());
    }

    #[test]
    fn wraps_around_without_losing_order() {
        let mut ring = ReadyRing::<3>::new();
        assert!(ring.push_back(1));
        assert!(ring.push_back(2));
        assert_eq!(ring.pop_front(), Some(1));
        assert!(ring.push_back(3));
        assert!(ring.push_back(4));
        assert!(ring.is_full());
        assert!(!ring.push_back(5));
        assert_eq!(ring.pop_front(), Some(2));
        assert_eq!(ring.pop_front(), Some(3));
        assert_eq!(ring.pop_front(), Some(4));
    }

    #[test]
    fn remove_keeps_relative_order() {
        let mut ring = ReadyRing::<4>::new();
        for value in [7u16, 8, 9] {
            assert!(ring.push_back(value));
        }
        assert!(ring.remove(8));
        assert!(!ring.remove(8));
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.pop_front(), Some(7));
        assert_eq!(ring.pop_front(), Some(9));
    }

    #[test]
    fn clear_resets_queue() {
        let mut ring = ReadyRing::<2>::new();
        assert!(ring.push_back(1));
        ring.clear();
        assert!(ring.is_empty());
        assert!(ring.push_back(2));
        assert_eq!(ring.pop_front(), Some(2));
    }
}
