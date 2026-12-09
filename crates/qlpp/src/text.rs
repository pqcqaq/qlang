//! 行切分与列号换算的共享小工具。
//!
//! 预处理器的输入输出都是「行」为单位的值：这里统一按 `\n` 切分、去掉行尾 `\r`
//! （Windows CRLF 归一化），并保证文件末尾没有换行时不会凭空多出一行。

/// 按 `\n` 切分文本，并去掉每行行尾的 `\r`。
///
/// - `"a\nb\n"` → `["a", "b"]`（末尾换行不产生空行）
/// - `"a\nb"` → `["a", "b"]`
/// - `""` → `[]`
pub(crate) fn split_lines(source: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut rest = source;
    while !rest.is_empty() {
        match rest.find('\n') {
            Some(position) => {
                lines.push(&rest[..position]);
                rest = &rest[position + 1..];
            }
            None => {
                lines.push(rest);
                rest = "";
            }
        }
    }
    lines
        .into_iter()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// 去掉 UTF-8 BOM（`\u{feff}`）；没有 BOM 时原样返回。
///
/// 诊断列号按字符数计算，BOM 会让第 1 行整体右移一列，因此在切行前统一剥离。
pub(crate) fn strip_bom(source: &str) -> &str {
    source.strip_prefix('\u{feff}').unwrap_or(source)
}

/// 把 `text` 内的字节偏移换算成 1 基的字符列号。
///
/// 越界时钳到 `text.len()`，落在 UTF-8 字符中间时向前回退到最近的字符边界，
/// 因此这个函数对任意偏移都不会 panic。
pub(crate) fn char_column(text: &str, byte_offset: usize) -> u32 {
    let mut end = byte_offset.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().count() as u32 + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_lines_keeps_inner_blank_lines_and_drops_final_newline() {
        assert_eq!(split_lines("a\n\nb\n"), vec!["a", "", "b"]);
        assert_eq!(split_lines("a"), vec!["a"]);
        assert_eq!(split_lines(""), Vec::<&str>::new());
        assert_eq!(split_lines("\n"), vec![""]);
    }

    #[test]
    fn split_lines_strips_cr_from_crlf() {
        assert_eq!(split_lines("a\r\nb\r\n"), vec!["a", "b"]);
        assert_eq!(split_lines("a\rb"), vec!["a\rb"]);
    }

    #[test]
    fn strips_utf8_bom() {
        assert_eq!(strip_bom("\u{feff}let x = 1;"), "let x = 1;");
        assert_eq!(strip_bom("let x = 1;"), "let x = 1;");
        assert_eq!(strip_bom(""), "");
    }

    #[test]
    fn char_column_is_one_based_and_utf8_aware() {
        assert_eq!(char_column("abc", 0), 1);
        assert_eq!(char_column("abc", 2), 3);
        assert_eq!(char_column("abc", 99), 4);
        // “中”占 3 字节：偏移 3 是字符边界，列号 2。
        assert_eq!(char_column("中x", 3), 2);
        // 偏移 2 落在“中”的字节中间，回退到偏移 0。
        assert_eq!(char_column("中x", 2), 1);
    }
}
