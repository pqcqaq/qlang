//! 极小 JSON 序列化工具（crate 不引入 serde_json，只用标准库）。
//!
//! 只实现了项目需要的那一点：把字符串转义成 JSON 字符串字面量。

/// 把 `value` 转义成带双引号的 JSON 字符串，例如 `"a\"b"`。
///
/// 非 ASCII 字符原样保留（输出是合法的 UTF-8 JSON）；控制字符转成 `\u00XX`。
pub(crate) fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            character if (character as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", character as u32));
            }
            character => out.push(character),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::json_string;

    #[test]
    fn escapes_quotes_and_backslashes() {
        assert_eq!(json_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
    }

    #[test]
    fn escapes_control_characters_but_keeps_unicode() {
        assert_eq!(json_string("a\nb\tc\u{1}"), "\"a\\nb\\tc\\u0001\"");
        assert_eq!(json_string("源码/main.ql"), "\"源码/main.ql\"");
    }
}
