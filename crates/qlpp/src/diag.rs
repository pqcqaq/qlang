//! 预处理器诊断：统一的 `文件:行:列: 错误：中文消息` 形状。

use std::fmt;

/// 一条预处理期诊断。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// 源文件显示路径（与 sourcemap 里的 `file` 一致）。
    pub file: String,
    /// 1 基行号。
    pub line: usize,
    /// 1 基字符列号。
    pub column: usize,
    /// 中文错误消息。
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn new(
        file: impl Into<String>,
        line: usize,
        column: usize,
        message: impl Into<String>,
    ) -> Self {
        Self {
            file: file.into(),
            line,
            column,
            message: message.into(),
        }
    }

    /// 渲染成一行可打印文本（CLI 直接写 stderr）。
    pub fn render(&self) -> String {
        format!(
            "{}:{}:{}: 错误：{}",
            self.file, self.line, self.column, self.message
        )
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.render())
    }
}

impl std::error::Error for Diagnostic {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_renders_file_line_column_and_chinese_message() {
        let diagnostic = Diagnostic::new("stdlib2/a.ql", 3, 7, "#include 路径为空");
        assert_eq!(
            diagnostic.render(),
            "stdlib2/a.ql:3:7: 错误：#include 路径为空"
        );
        assert_eq!(diagnostic.to_string(), diagnostic.render());
    }
}
