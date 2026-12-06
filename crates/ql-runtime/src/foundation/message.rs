//! 无堆陷阱文案：在 `no_std` 下把可读诊断拼进一块固定缓冲区。
//!
//! 宿主实现能直接 `format!` + 写 stderr；裸机既没有分配器，也不能假设有
//! `stderr`。这里只保留"往固定缓冲区里追加"这一最小能力：
//!
//! - **只接受整段 `&str` 追加**：永远不在多字节 UTF-8 字符中间截断，因此缓冲区
//!   内容任何时刻都是合法 UTF-8；
//! - 放不下时置 `truncated` 并返回 `fmt::Error`，而不是写一半或 panic ——
//!   陷阱路径本身绝不能再 panic（那会把诊断信息彻底吞掉）。

use core::fmt::{self, Write};

/// 一条陷阱文案的容量。死锁诊断（当前上下文、就绪队列、根上下文状态、等待目标）
/// 是最长的文案，512 字节足够覆盖它并留出余量。
pub(crate) const TRAP_LINE_BYTES: usize = 512;

/// 固定容量、无堆的陷阱文案缓冲区。
pub(crate) struct TrapLine<const N: usize> {
    buf: [u8; N],
    len: usize,
    truncated: bool,
}

#[allow(dead_code)]
impl<const N: usize> TrapLine<N> {
    /// 建一个空缓冲区。``N`` 为 0 的实例没有意义，但也不需要在这层禁止。
    pub(crate) const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
            truncated: false,
        }
    }

    /// 已写入的合法 UTF-8 文本。
    pub(crate) fn as_str(&self) -> &str {
        // 不变量：所有写入都来自完整 `&str`，所以缓冲区前缀天然是合法 UTF-8。
        // 万一未来有别的路径写坏字节，也不能在这里 panic：退回空串，让平台层
        // 至少还能输出其它诊断。
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }

    /// 已写入字节数。
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// 是否发生过截断（写满后再追加）。
    pub(crate) fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// 是否还没写入任何内容。
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl<const N: usize> Write for TrapLine<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let bytes = s.as_bytes();
        if self.len + bytes.len() > N {
            // 整段放不下：不写半截（半截可能正好切在多字节字符中间），置位后拒绝。
            self.truncated = true;
            return Err(fmt::Error);
        }
        self.buf[self.len..self.len + bytes.len()].copy_from_slice(bytes);
        self.len += bytes.len();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_prefix_and_numbers() {
        let mut line = TrapLine::<128>::new();
        write!(&mut line, "qlang runtime trap: fiber #{} finished", 42).unwrap();
        assert_eq!(line.as_str(), "qlang runtime trap: fiber #42 finished");
        assert!(!line.is_truncated());
    }

    #[test]
    fn unicode_is_never_split() {
        let mut line = TrapLine::<8>::new();
        // "中文" 是 6 字节，放得下；再追一个 3 字节字符会整段失败。
        write!(&mut line, "中文").unwrap();
        assert_eq!(line.as_str(), "中文");
        assert!(write!(&mut line, "栈").is_err());
        assert_eq!(line.as_str(), "中文");
        assert!(line.is_truncated());
    }

    #[test]
    fn empty_by_default() {
        let line = TrapLine::<16>::new();
        assert!(line.is_empty());
        assert_eq!(line.len(), 0);
        assert_eq!(line.as_str(), "");
        assert!(!line.is_truncated());
    }
}
