//! 指令行词法/语法：把 `#include "x"` 这样的一行切成 [`Directive`]。
//!
//! 只做行级解析，不负责文件读取、宏表与条件栈（那些在 `engine` 里）。
//! 词法约定：
//! - `#` 必须是行首第一个非空白字符（与 C 预处理一致）。
//! - 指令关键字只允许 ASCII 字母/数字/下划线，关键字与参数之间空白可有可无。
//! - 行尾 `//` 注释在**字符串字面量之外**时被剥掉（宏值不会把注释带进展开结果）。
//! - `#include` 的路径按字面量处理，反斜杠不转义（Windows 路径可直接写）。

use crate::text::char_column;

/// 一条预处理指令。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Directive {
    Include {
        path: String,
        column: u32,
    },
    Define {
        name: String,
        value: String,
        column: u32,
    },
    Undef {
        name: String,
    },
    Ifdef {
        name: String,
    },
    Ifndef {
        name: String,
    },
    If {
        expression: String,
        column: u32,
    },
    Elif {
        expression: String,
        column: u32,
    },
    Else,
    Endif,
    Error {
        message: String,
        column: u32,
    },
    PragmaOnce,
    PragmaOther {
        name: String,
    },
    Null,
}

/// 指令解析错误；`column` 是 1 基字符列号（绝对到整行）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParseError {
    pub message: String,
    pub column: u32,
}

/// 这一行是否以 `#` 开头（允许前导空白）。
pub(crate) fn is_directive_line(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

/// 取 `#` 后面的指令关键字；`#` 后面什么都没有时返回 `Some("")`（空指令）。
///
/// 调用方需先用 [`is_directive_line`] 判断；本函数对非指令行返回 `None`。
pub(crate) fn directive_keyword(line: &str) -> Option<&str> {
    let hash = line.find('#')?;
    if !line[..hash].trim().is_empty() {
        return None;
    }
    let rest = line[hash + 1..].trim_start();
    let end = rest
        .find(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .unwrap_or(rest.len());
    Some(&rest[..end])
}

/// 解析一行指令。
pub(crate) fn parse(line: &str) -> Result<Directive, ParseError> {
    let Some(hash) = line.find('#') else {
        return Err(ParseError {
            message: "不是预处理指令".to_string(),
            column: 1,
        });
    };
    let after_hash = &line[hash + 1..];
    let after_hash_trimmed = after_hash.trim_start();
    let word_offset = hash + 1 + (after_hash.len() - after_hash_trimmed.len());
    let keyword_column = char_column(line, word_offset);

    let body = strip_line_comment(after_hash_trimmed).trim();
    if body.is_empty() {
        return Ok(Directive::Null);
    }

    let (word, remainder) = split_word(body);
    if word.is_empty() {
        return Err(ParseError {
            message: format!("无法识别的预处理指令 \"{}\"", body),
            column: keyword_column,
        });
    }
    let remainder_offset = word_offset + word.len();
    let remainder_column = char_column(line, remainder_offset);

    match word {
        "include" => {
            let (path, column) = parse_include_path(line, remainder, remainder_offset)?;
            Ok(Directive::Include { path, column })
        }
        "define" => {
            let (name, name_remainder) = split_word(remainder.trim_start());
            if name.is_empty() {
                return Err(ParseError {
                    message: "#define 需要一个合法的宏名字".to_string(),
                    column: remainder_column,
                });
            }
            // `#define` 的名字必须从字母/下划线开始；`split_word` 只吃 ASCII 标识符字符，
            // 因此数字开头/非 ASCII 开头都会落空，这里补一条更直白的消息。
            let value = name_remainder.trim().to_string();
            Ok(Directive::Define {
                name: name.to_string(),
                value,
                column: keyword_column,
            })
        }
        "undef" => {
            let name = required_name(remainder, remainder_column, "#undef")?;
            Ok(Directive::Undef { name })
        }
        "ifdef" => {
            let name = required_name(remainder, remainder_column, "#ifdef")?;
            Ok(Directive::Ifdef { name })
        }
        "ifndef" => {
            let name = required_name(remainder, remainder_column, "#ifndef")?;
            Ok(Directive::Ifndef { name })
        }
        "if" | "elif" => {
            let expression_source = remainder.trim_start();
            let leading = remainder.len() - expression_source.len();
            let expression = expression_source.trim().to_string();
            if expression.is_empty() {
                return Err(ParseError {
                    message: format!("#{word} 需要一个表达式"),
                    column: remainder_column,
                });
            }
            let column = char_column(line, remainder_offset + leading);
            if word == "if" {
                Ok(Directive::If { expression, column })
            } else {
                Ok(Directive::Elif { expression, column })
            }
        }
        "else" => Ok(Directive::Else),
        "endif" => Ok(Directive::Endif),
        "error" => {
            let message = parse_error_message(remainder);
            Ok(Directive::Error {
                message,
                column: keyword_column,
            })
        }
        "pragma" => {
            let (pragma, rest) = split_word(remainder.trim_start());
            if pragma == "once" && rest.trim().is_empty() {
                Ok(Directive::PragmaOnce)
            } else {
                Ok(Directive::PragmaOther {
                    name: pragma.to_string(),
                })
            }
        }
        other => Err(ParseError {
            message: format!("未知预处理指令 \"#{other}\""),
            column: keyword_column,
        }),
    }
}

/// 剥掉字符串字面量之外的第一个行尾 `//` 注释，返回前缀。
pub(crate) fn strip_line_comment(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut in_string = false;
    let mut escaped = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if byte == b'"' {
            in_string = true;
        } else if byte == b'/' && index + 1 < bytes.len() && bytes[index + 1] == b'/' {
            return &text[..index];
        }
        index += 1;
    }
    text
}

/// 取文本开头的 ASCII 标识符（`[A-Za-z_][A-Za-z0-9_]*` 的前缀），返回 (标识符, 剩余)。
fn split_word(text: &str) -> (&str, &str) {
    let bytes = text.as_bytes();
    // 名字允许数字与下划线，但首字符只能是字母/下划线；从首字符开始连续吃到
    // 非标识符字符为止。
    let Some(first) = bytes.first() else {
        return ("", text);
    };
    if !first.is_ascii_alphabetic() && *first != b'_' {
        return ("", text);
    }
    let mut end = 1;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    (&text[..end], &text[end..])
}

fn required_name(
    remainder: &str,
    remainder_column: u32,
    directive: &str,
) -> Result<String, ParseError> {
    let source = remainder.trim_start();
    let (name, rest) = split_word(source);
    if name.is_empty() {
        return Err(ParseError {
            message: format!("{directive} 需要一个宏名字"),
            column: remainder_column,
        });
    }
    if !rest.trim().is_empty() {
        return Err(ParseError {
            message: format!("{directive} 后面不能有其他内容"),
            column: remainder_column,
        });
    }
    Ok(name.to_string())
}

fn parse_include_path(
    line: &str,
    remainder: &str,
    remainder_offset: usize,
) -> Result<(String, u32), ParseError> {
    let source = remainder.trim_start();
    let leading = remainder.len() - source.len();
    let column = char_column(line, remainder_offset + leading);
    if !source.starts_with('"') {
        return Err(ParseError {
            message: "#include 需要一个用双引号括起来的路径".to_string(),
            column,
        });
    }
    let after_quote = &source[1..];
    let Some(end) = after_quote.find('"') else {
        return Err(ParseError {
            message: "#include 路径缺少结尾的双引号".to_string(),
            column,
        });
    };
    let path = &after_quote[..end];
    if path.is_empty() {
        return Err(ParseError {
            message: "#include 路径不能为空".to_string(),
            column,
        });
    }
    if !after_quote[end + 1..].trim().is_empty() {
        return Err(ParseError {
            message: "#include 路径后有多余内容".to_string(),
            column,
        });
    }
    Ok((path.to_string(), column))
}

fn parse_error_message(remainder: &str) -> String {
    let source = remainder.trim();
    if source.len() >= 2 && source.starts_with('"') && source.ends_with('"') {
        source[1..source.len() - 1].to_string()
    } else {
        source.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_quoted_include() {
        assert_eq!(
            parse("  #include \"sub/child.qlh\"  "),
            Ok(Directive::Include {
                path: "sub/child.qlh".to_string(),
                column: 12,
            })
        );
        assert_eq!(
            parse("#include\"a.qlh\""),
            Ok(Directive::Include {
                path: "a.qlh".to_string(),
                column: 9,
            })
        );
    }

    #[test]
    fn rejects_bad_include_paths() {
        let error = parse("#include a.qlh").unwrap_err();
        assert!(error.message.contains("双引号"), "{}", error.message);

        let error = parse("#include \"a.qlh").unwrap_err();
        assert!(error.message.contains("结尾"), "{}", error.message);

        let error = parse("#include \"\"").unwrap_err();
        assert!(error.message.contains("不能为空"), "{}", error.message);

        let error = parse("#include \"a.qlh\" trailing").unwrap_err();
        assert!(error.message.contains("多余内容"), "{}", error.message);
    }

    #[test]
    fn parses_define_with_and_without_value() {
        assert_eq!(
            parse("#define WIDTH 3"),
            Ok(Directive::Define {
                name: "WIDTH".to_string(),
                value: "3".to_string(),
                column: 2,
            })
        );
        assert_eq!(
            parse("#define FLAG"),
            Ok(Directive::Define {
                name: "FLAG".to_string(),
                value: String::new(),
                column: 2,
            })
        );
        assert_eq!(
            parse("#define TEXT \"a b\""),
            Ok(Directive::Define {
                name: "TEXT".to_string(),
                value: "\"a b\"".to_string(),
                column: 2,
            })
        );
    }

    #[test]
    fn rejects_define_without_valid_name() {
        let error = parse("#define 123 4").unwrap_err();
        assert!(error.message.contains("宏名字"), "{}", error.message);
    }

    #[test]
    fn parses_undef() {
        assert_eq!(
            parse("#undef WIDTH"),
            Ok(Directive::Undef {
                name: "WIDTH".to_string()
            })
        );
        assert!(parse("#undef").is_err());
    }

    #[test]
    fn parses_conditional_directives() {
        assert_eq!(
            parse("#ifdef QLANG_OS_WINDOWS"),
            Ok(Directive::Ifdef {
                name: "QLANG_OS_WINDOWS".to_string()
            })
        );
        assert_eq!(
            parse("#ifndef QLANG_OS_WINDOWS"),
            Ok(Directive::Ifndef {
                name: "QLANG_OS_WINDOWS".to_string()
            })
        );
        assert_eq!(
            parse("#if defined(X) && X > 1"),
            Ok(Directive::If {
                expression: "defined(X) && X > 1".to_string(),
                column: 5,
            })
        );
        assert_eq!(
            parse("#elif X == 2"),
            Ok(Directive::Elif {
                expression: "X == 2".to_string(),
                column: 7,
            })
        );
        assert_eq!(parse("#else"), Ok(Directive::Else));
        assert_eq!(parse("#endif"), Ok(Directive::Endif));
        assert!(parse("#if").is_err());
        assert!(parse("#elif").is_err());
    }

    #[test]
    fn parses_error_directive() {
        assert_eq!(
            parse("#error \"不支持裸机\""),
            Ok(Directive::Error {
                message: "不支持裸机".to_string(),
                column: 2,
            })
        );
        // 不强制引号，未加引号时整段都是消息（与 C 的 `#error` 一致）。
        assert_eq!(
            parse("#error 裸机不支持"),
            Ok(Directive::Error {
                message: "裸机不支持".to_string(),
                column: 2,
            })
        );
    }

    #[test]
    fn parses_pragma_variants() {
        assert_eq!(parse("#pragma once"), Ok(Directive::PragmaOnce));
        assert_eq!(
            parse("#pragma message \"x\""),
            Ok(Directive::PragmaOther {
                name: "message".to_string()
            })
        );
    }

    #[test]
    fn rejects_unknown_directive() {
        let error = parse("#include_next \"a\"").unwrap_err();
        assert!(
            error.message.contains("未知预处理指令"),
            "{}",
            error.message
        );
        assert!(error.message.contains("include_next"), "{}", error.message);
    }

    #[test]
    fn treats_hash_alone_as_null_directive() {
        assert_eq!(parse("#"), Ok(Directive::Null));
        assert_eq!(parse("  #   "), Ok(Directive::Null));
        assert_eq!(parse("# // only a comment"), Ok(Directive::Null));
    }

    #[test]
    fn strips_trailing_comment_but_not_inside_strings() {
        assert_eq!(
            parse("#define MAX 10 // 上限"),
            Ok(Directive::Define {
                name: "MAX".to_string(),
                value: "10".to_string(),
                column: 2,
            })
        );
        assert_eq!(
            parse("#define URL \"a//b\""),
            Ok(Directive::Define {
                name: "URL".to_string(),
                value: "\"a//b\"".to_string(),
                column: 2,
            })
        );
        assert_eq!(strip_line_comment("x // y"), "x ");
        assert_eq!(strip_line_comment("\"//\" // y"), "\"//\" ");
        assert_eq!(strip_line_comment("x"), "x");
    }

    #[test]
    fn classifies_directive_lines_and_keywords() {
        assert!(is_directive_line("#include \"a\""));
        assert!(is_directive_line("   #define A 1"));
        assert!(!is_directive_line("let x = 1; // # not here"));
        assert_eq!(directive_keyword("#include \"a\""), Some("include"));
        assert_eq!(directive_keyword("   #  ifdef X"), Some("ifdef"));
        assert_eq!(directive_keyword("#"), Some(""));
        assert_eq!(directive_keyword("x #include"), None);
    }
}
