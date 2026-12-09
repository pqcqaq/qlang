//! 宏表与行内文本展开。
//!
//! v1 只支持对象式宏：展开是**单趟、非递归**的（与设计文档的 v1 非目标一致），
//! 且不会展开字符串字面量、`//` 行注释、`/* */` 块注释里的内容。
//! 块注释状态由调用方跨行保存。

use std::collections::HashMap;

/// 宏定义（值 + 首次定义位置，用于重复定义诊断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MacroDef {
    pub value: String,
    pub file: String,
    pub line: usize,
}

/// 宏表：名字 → 定义。
#[derive(Debug, Default)]
pub(crate) struct MacroTable {
    definitions: HashMap<String, MacroDef>,
}

impl MacroTable {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn is_defined(&self, name: &str) -> bool {
        self.definitions.contains_key(name)
    }

    pub(crate) fn value(&self, name: &str) -> Option<&str> {
        self.definitions.get(name).map(|definition| definition.value.as_str())
    }

    /// 静默定义/覆盖（内置宏、`-D` 覆盖用，不产生诊断）。
    pub(crate) fn define_silent(&mut self, name: &str, value: String) {
        self.definitions.insert(
            name.to_string(),
            MacroDef {
                value,
                file: "<内置>".to_string(),
                line: 0,
            },
        );
    }

    /// 用户代码里的 `#define`：同值重复定义允许，异值报错（错误消息带首次定义位置）。
    pub(crate) fn define_at(
        &mut self,
        name: &str,
        value: String,
        file: &str,
        line: usize,
    ) -> Result<(), String> {
        if let Some(existing) = self.definitions.get(name) {
            if existing.value == value {
                return Ok(());
            }
            return Err(format!(
                "宏 \"{name}\" 已在 {}:{} 定义为 \"{}\"，不能重新定义为 \"{value}\"",
                existing.file, existing.line, existing.value
            ));
        }
        self.definitions.insert(
            name.to_string(),
            MacroDef {
                value,
                file: file.to_string(),
                line,
            },
        );
        Ok(())
    }

    pub(crate) fn undefine(&mut self, name: &str) {
        self.definitions.remove(name);
    }
}

/// 标识符首字符：ASCII 字母/下划线，或任意非 ASCII 字符（与 Qlang lexer 一致）。
pub(crate) fn is_identifier_start(character: char) -> bool {
    character == '_' || character.is_alphabetic() || (character as u32) >= 0x80
}

/// 标识符后续字符。
pub(crate) fn is_identifier_continue(character: char) -> bool {
    character == '_' || character.is_alphanumeric() || (character as u32) >= 0x80
}

/// 从 `text` 开头取一个标识符，返回 (标识符, 剩余)。
fn split_identifier(text: &str) -> (&str, &str) {
    let mut end = 0;
    for character in text.chars() {
        if end == 0 {
            if !is_identifier_start(character) {
                break;
            }
        } else if !is_identifier_continue(character) {
            break;
        }
        end += character.len_utf8();
    }
    (&text[..end], &text[end..])
}

/// 展开一行文本中的宏；`block_comment` 是跨行块注释状态，会被就地更新。
///
/// 只替换“完整标识符”且该标识符在宏表里有定义；单趟不递归。
pub(crate) fn expand_line(line: &str, macros: &MacroTable, block_comment: &mut bool) -> String {
    let mut output = String::with_capacity(line.len());
    let mut index = 0;
    let mut in_string = false;
    while index < line.len() {
        let rest = &line[index..];
        let character = rest.chars().next().expect("index 落在字符边界上");
        if *block_comment {
            output.push(character);
            index += character.len_utf8();
            if character == '*' && rest[character.len_utf8()..].starts_with('/') {
                output.push('/');
                index += 1;
                *block_comment = false;
            }
            continue;
        }
        if in_string {
            output.push(character);
            index += character.len_utf8();
            if character == '\\' {
                if let Some(escaped) = line[index..].chars().next() {
                    output.push(escaped);
                    index += escaped.len_utf8();
                }
                continue;
            }
            if character == '"' {
                in_string = false;
            }
            continue;
        }
        if rest.starts_with("//") {
            output.push_str(rest);
            break;
        }
        if rest.starts_with("/*") {
            output.push_str("/*");
            index += 2;
            *block_comment = true;
            continue;
        }
        if character == '"' {
            in_string = true;
            output.push('"');
            index += 1;
            continue;
        }
        if is_identifier_start(character) {
            let (word, remaining) = split_identifier(rest);
            match macros.value(word) {
                Some(value) => output.push_str(value),
                None => output.push_str(word),
            }
            index += line.len() - index - remaining.len();
            continue;
        }
        output.push(character);
        index += character.len_utf8();
    }
    output
}

/// 若这一行是“包含保护宏”的开头（`#ifndef NAME`），返回宏名字。
pub(crate) fn include_guard_start(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let after = rest.strip_prefix("ifndef")?;
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    let (name, remaining) = split_identifier(after.trim_start());
    if name.is_empty() || !remaining.trim().is_empty() {
        return None;
    }
    Some(name)
}

/// 这一行是否是没有附带内容的 `#endif`（包含保护的收尾）。
pub(crate) fn is_include_guard_end(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('#') else {
        return false;
    };
    rest.trim() == "endif"
}

/// 这一行是否是“有意义”的行（非空、非注释开头），用于包含保护检测。
pub(crate) fn is_meaningful_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    !trimmed.is_empty() && !trimmed.starts_with("//") && !trimmed.starts_with("/*")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(pairs: &[(&str, &str)]) -> MacroTable {
        let mut table = MacroTable::new();
        for (name, value) in pairs {
            table.define_silent(name, (*value).to_string());
        }
        table
    }

    #[test]
    fn expands_whole_identifiers_only() {
        let macros = table(&[("WIDTH", "3"), ("A", "1"), ("X", "x")]);
        assert_eq!(
            expand_line("let w = WIDTH;", &macros, &mut false),
            "let w = 3;"
        );
        assert_eq!(
            expand_line("WIDTH + WIDTH", &macros, &mut false),
            "3 + 3"
        );
        // 前缀/后缀相同的更长标识符不是完整标识符，不展开。
        assert_eq!(
            expand_line("WIDTHX X1 _X X_Y", &macros, &mut false),
            "WIDTHX X1 _X X_Y"
        );
    }

    #[test]
    fn does_not_expand_inside_strings() {
        let macros = table(&[("A", "1")]);
        assert_eq!(
            expand_line("\"A\" + A", &macros, &mut false),
            "\"A\" + 1"
        );
        // 转义引号不应提前结束字符串。
        assert_eq!(
            expand_line("\"a\\\"A\" A", &macros, &mut false),
            "\"a\\\"A\" 1"
        );
    }

    #[test]
    fn does_not_expand_inside_comments() {
        let macros = table(&[("A", "1")]);
        assert_eq!(
            expand_line("A // A here", &macros, &mut false),
            "1 // A here"
        );
        assert_eq!(
            expand_line("/* A */ A", &macros, &mut false),
            "/* A */ 1"
        );
    }

    #[test]
    fn carries_block_comment_state_across_lines() {
        let macros = table(&[("A", "1")]);
        let mut state = false;
        assert_eq!(expand_line("/* start A", &macros, &mut state), "/* start A");
        assert!(state);
        assert_eq!(expand_line("A still", &macros, &mut state), "A still");
        assert_eq!(expand_line("A */ A", &macros, &mut state), "A */ 1");
        assert!(!state);
    }

    #[test]
    fn reports_conflicting_redefinition() {
        let mut macros = MacroTable::new();
        assert_eq!(macros.define_at("A", "1".to_string(), "a.ql", 3), Ok(()));
        // 同值重复定义允许。
        assert_eq!(macros.define_at("A", "1".to_string(), "b.ql", 9), Ok(()));
        let error = macros
            .define_at("A", "2".to_string(), "b.ql", 9)
            .unwrap_err();
        assert!(error.contains("\"A\""), "{error}");
        assert!(error.contains("a.ql:3"), "{error}");
    }

    #[test]
    fn undefines_macros() {
        let mut macros = table(&[("A", "1")]);
        assert!(macros.is_defined("A"));
        macros.undefine("A");
        assert!(!macros.is_defined("A"));
        assert_eq!(
            expand_line("A", &macros, &mut false),
            "A",
            "未定义后不再展开"
        );
    }

    #[test]
    fn detects_include_guard_markers() {
        assert_eq!(include_guard_start("#ifndef HEADER_QLH"), Some("HEADER_QLH"));
        assert_eq!(
            include_guard_start("   #  ifndef   FOO_H   "),
            Some("FOO_H")
        );
        assert_eq!(include_guard_start("#ifdef FOO_H"), None);
        assert_eq!(include_guard_start("#ifndef"), None);
        assert_eq!(include_guard_start("#ifndef FOO_H extra"), None);
        assert_eq!(include_guard_start("code #ifndef X"), None);
        assert!(is_include_guard_end("#endif"));
        assert!(is_include_guard_end("  #  endif  "));
        assert!(!is_include_guard_end("#endif // 收尾"));
        assert!(is_meaningful_line("code"));
        assert!(!is_meaningful_line("   "));
        assert!(!is_meaningful_line("// 注释"));
    }
}
