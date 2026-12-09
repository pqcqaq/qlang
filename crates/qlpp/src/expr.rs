//! `#if` / `#elif` 表达式：词法、递归下降解析与整数求值。
//!
//! 支持的语法（优先级从低到高）：
//! `||` < `&&` < `==`/`!=` < `<`/`>`/`<=`/`>=` < 一元 `!` < 原子（整数、
//! `defined(NAME)`/`defined NAME`、宏名字、括号）。所有值都是 `i64`，真值为非零。
//! 未定义的标识符求值为 0（与 C 一致）；宏的值必须是可解析的十进制整数，否则报错。

use std::fmt;

/// 宏表查询接口：`defined(NAME)` 与标识符求值都通过它完成。
pub(crate) trait MacroLookup {
    fn is_defined(&self, name: &str) -> bool;
    fn value(&self, name: &str) -> Option<&str>;
}

/// 表达式错误；`offset` 是相对表达式开头的字符偏移。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExprError {
    pub message: String,
    pub offset: usize,
}

impl ExprError {
    fn new(message: impl Into<String>, offset: usize) -> Self {
        ExprError {
            message: message.into(),
            offset,
        }
    }
}

impl fmt::Display for ExprError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// 求值一个 `#if`/`#elif` 表达式。
pub(crate) fn evaluate(expression: &str, lookup: &dyn MacroLookup) -> Result<i64, ExprError> {
    let tokens = tokenize(expression)?;
    let mut parser = Parser {
        tokens,
        index: 0,
        lookup,
        expression_end: expression.len(),
    };
    let value = parser.parse_or()?;
    if let Some(token) = parser.peek() {
        if matches!(token.kind, TokenKind::RightParen) {
            return Err(ExprError::new("多余的右括号 \")\"", token.offset));
        }
        return Err(ExprError::new(
            format!("表达式中有多余内容 \"{}\"", token.text),
            token.offset,
        ));
    }
    Ok(value)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    Integer(i64),
    Identifier(String),
    Operator(String),
    LeftParen,
    RightParen,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    text: String,
    offset: usize,
}

fn tokenize(expression: &str) -> Result<Vec<Token>, ExprError> {
    let bytes = expression.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        let start = index;
        if byte.is_ascii_digit() {
            let mut end = index + 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            let text = &expression[start..end];
            let value = text.parse::<i64>().map_err(|_| {
                ExprError::new(format!("整数常量 \"{text}\" 超出可表示范围"), start)
            })?;
            tokens.push(Token {
                kind: TokenKind::Integer(value),
                text: text.to_string(),
                offset: start,
            });
            index = end;
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let mut end = index + 1;
            while end < bytes.len() {
                let next = bytes[end];
                if next.is_ascii_alphanumeric() || next == b'_' || next >= 0x80 {
                    end += 1;
                } else {
                    break;
                }
            }
            let text = expression[start..end].to_string();
            tokens.push(Token {
                kind: TokenKind::Identifier(text.clone()),
                text,
                offset: start,
            });
            index = end;
            continue;
        }
        let rest = &expression[start..];
        if let Some(operator) = ["&&", "||", "==", "!=", "<=", ">="]
            .iter()
            .find(|operator| rest.starts_with(**operator))
        {
            tokens.push(Token {
                kind: TokenKind::Operator(operator.to_string()),
                text: operator.to_string(),
                offset: start,
            });
            index += operator.len();
            continue;
        }
        match byte {
            b'(' => {
                tokens.push(Token {
                    kind: TokenKind::LeftParen,
                    text: "(".to_string(),
                    offset: start,
                });
                index += 1;
            }
            b')' => {
                tokens.push(Token {
                    kind: TokenKind::RightParen,
                    text: ")".to_string(),
                    offset: start,
                });
                index += 1;
            }
            b'<' | b'>' | b'!' => {
                let text = (byte as char).to_string();
                tokens.push(Token {
                    kind: TokenKind::Operator(text.clone()),
                    text,
                    offset: start,
                });
                index += 1;
            }
            _ => {
                let character = rest.chars().next().unwrap_or('\u{fffd}');
                return Err(ExprError::new(
                    format!("表达式中有无法识别的字符 \"{character}\""),
                    start,
                ));
            }
        }
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    index: usize,
    lookup: &'a dyn MacroLookup,
    expression_end: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    fn peek_operator(&self, operator: &str) -> bool {
        matches!(
            self.peek(),
            Some(Token {
                kind: TokenKind::Operator(found),
                ..
            }) if found == operator
        )
    }

    fn end_offset(&self) -> usize {
        self.tokens
            .last()
            .map(|token| token.offset + token.text.len())
            .unwrap_or(self.expression_end)
    }

    fn parse_or(&mut self) -> Result<i64, ExprError> {
        let mut value = self.parse_and()?;
        while self.peek_operator("||") {
            self.next();
            let right = self.parse_and()?;
            value = i64::from(value != 0 || right != 0);
        }
        Ok(value)
    }

    fn parse_and(&mut self) -> Result<i64, ExprError> {
        let mut value = self.parse_equality()?;
        while self.peek_operator("&&") {
            self.next();
            let right = self.parse_equality()?;
            value = i64::from(value != 0 && right != 0);
        }
        Ok(value)
    }

    fn parse_equality(&mut self) -> Result<i64, ExprError> {
        let mut value = self.parse_relational()?;
        loop {
            if self.peek_operator("==") {
                self.next();
                let right = self.parse_relational()?;
                value = i64::from(value == right);
            } else if self.peek_operator("!=") {
                self.next();
                let right = self.parse_relational()?;
                value = i64::from(value != right);
            } else {
                return Ok(value);
            }
        }
    }

    fn parse_relational(&mut self) -> Result<i64, ExprError> {
        let mut value = self.parse_unary()?;
        loop {
            if self.peek_operator("<") {
                self.next();
                let right = self.parse_unary()?;
                value = i64::from(value < right);
            } else if self.peek_operator(">") {
                self.next();
                let right = self.parse_unary()?;
                value = i64::from(value > right);
            } else if self.peek_operator("<=") {
                self.next();
                let right = self.parse_unary()?;
                value = i64::from(value <= right);
            } else if self.peek_operator(">=") {
                self.next();
                let right = self.parse_unary()?;
                value = i64::from(value >= right);
            } else {
                return Ok(value);
            }
        }
    }

    fn parse_unary(&mut self) -> Result<i64, ExprError> {
        if self.peek_operator("!") {
            self.next();
            let value = self.parse_unary()?;
            return Ok(i64::from(value == 0));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<i64, ExprError> {
        let Some(token) = self.next() else {
            return Err(ExprError::new("表达式不完整", self.end_offset()));
        };
        match token.kind {
            TokenKind::Integer(value) => Ok(value),
            TokenKind::Identifier(name) => {
                if name == "defined" {
                    return self.parse_defined();
                }
                match self.lookup.value(&name) {
                    None => Ok(0),
                    Some(text) => text.trim().parse::<i64>().map_err(|_| {
                        ExprError::new(
                            format!(
                                "宏 \"{name}\" 的值 \"{}\" 不是整数常量",
                                text.trim()
                            ),
                            token.offset,
                        )
                    }),
                }
            }
            TokenKind::LeftParen => {
                let value = self.parse_or()?;
                if self.next().is_none() {
                    return Err(ExprError::new("缺少右括号 \")\"", self.end_offset()));
                }
                if !matches!(
                    self.tokens.get(self.index - 1).map(|token| &token.kind),
                    Some(TokenKind::RightParen)
                ) {
                    return Err(ExprError::new(
                        "缺少右括号 \")\"",
                        self.tokens
                            .get(self.index - 1)
                            .map(|token| token.offset)
                            .unwrap_or_else(|| self.end_offset()),
                    ));
                }
                Ok(value)
            }
            TokenKind::RightParen => Err(ExprError::new("多余的右括号 \")\"", token.offset)),
            TokenKind::Operator(operator) => Err(ExprError::new(
                format!("不支持的运算符 \"{operator}\""),
                token.offset,
            )),
        }
    }

    fn parse_defined(&mut self) -> Result<i64, ExprError> {
        let parenthesized = matches!(
            self.peek().map(|token| &token.kind),
            Some(TokenKind::LeftParen)
        );
        if parenthesized {
            self.next();
        }
        let Some(token) = self.next() else {
            return Err(ExprError::new(
                "defined 后面需要宏名字",
                self.end_offset(),
            ));
        };
        let TokenKind::Identifier(name) = token.kind else {
            return Err(ExprError::new(
                format!("\"{}\" 不是合法的宏名字", token.text),
                token.offset,
            ));
        };
        if parenthesized {
            match self.next() {
                Some(Token {
                    kind: TokenKind::RightParen,
                    ..
                }) => {}
                Some(other) => {
                    return Err(ExprError::new(
                        "defined 表达式缺少右括号 \")\"",
                        other.offset,
                    ))
                }
                None => {
                    return Err(ExprError::new(
                        "defined 表达式缺少右括号 \")\"",
                        self.end_offset(),
                    ))
                }
            }
        }
        Ok(i64::from(self.lookup.is_defined(&name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct TestLookup(HashMap<String, String>);

    impl TestLookup {
        fn new(pairs: &[(&str, &str)]) -> Self {
            TestLookup(
                pairs
                    .iter()
                    .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
                    .collect(),
            )
        }
    }

    impl MacroLookup for TestLookup {
        fn is_defined(&self, name: &str) -> bool {
            self.0.contains_key(name)
        }

        fn value(&self, name: &str) -> Option<&str> {
            self.0.get(name).map(String::as_str)
        }
    }

    fn eval(source: &str, pairs: &[(&str, &str)]) -> Result<i64, ExprError> {
        evaluate(source, &TestLookup::new(pairs))
    }

    #[test]
    fn evaluates_integer_literals() {
        assert_eq!(eval("0", &[]), Ok(0));
        assert_eq!(eval("42", &[]), Ok(42));
        assert_eq!(eval("  7  ", &[]), Ok(7));
    }

    #[test]
    fn evaluates_defined_both_forms() {
        let pairs = [("FEATURE", "1")];
        assert_eq!(eval("defined(FEATURE)", &pairs), Ok(1));
        assert_eq!(eval("defined FEATURE", &pairs), Ok(1));
        assert_eq!(eval("defined(MISSING)", &pairs), Ok(0));
        assert_eq!(eval("!defined(MISSING)", &pairs), Ok(1));
    }

    #[test]
    fn evaluates_macro_values_and_undefined_identifiers() {
        let pairs = [("WIDTH", "3"), ("FLAG", "0")];
        assert_eq!(eval("WIDTH", &pairs), Ok(3));
        assert_eq!(eval("FLAG", &pairs), Ok(0));
        // 未定义标识符按 0 处理，与 C 一致。
        assert_eq!(eval("UNDEFINED_THING", &pairs), Ok(0));
        assert_eq!(eval("UNDEFINED_THING == 0", &pairs), Ok(1));
    }

    #[test]
    fn respects_operator_precedence() {
        assert_eq!(eval("1 + 1", &[]).unwrap_err().message.contains("字符"), true);
        assert_eq!(eval("2 > 1 && 3 > 2", &[]), Ok(1));
        assert_eq!(eval("2 > 1 || 0", &[]), Ok(1));
        assert_eq!(eval("!0 && 1", &[]), Ok(1));
        assert_eq!(eval("1 == 2 || 3 != 4", &[]), Ok(1));
        assert_eq!(eval("1 + 2", &[]).is_err(), true);
    }

    #[test]
    fn evaluates_comparisons_and_parentheses() {
        assert_eq!(eval("1 < 2", &[]), Ok(1));
        assert_eq!(eval("2 < 1", &[]), Ok(0));
        assert_eq!(eval("2 <= 2", &[]), Ok(1));
        assert_eq!(eval("3 >= 4", &[]), Ok(0));
        assert_eq!(eval("(1 == 1) && (2 == 2)", &[]), Ok(1));
        assert_eq!(eval("((3))", &[]), Ok(3));
    }

    #[test]
    fn reports_syntax_errors() {
        assert!(eval("(1", &[]).unwrap_err().message.contains("右括号"));
        assert!(eval("1)", &[]).unwrap_err().message.contains("右括号"));
        assert!(eval("defined", &[]).unwrap_err().message.contains("宏名字"));
        assert!(eval("", &[]).unwrap_err().message.contains("不完整"));
        assert!(eval("1 2", &[]).unwrap_err().message.contains("多余内容"));
        assert!(eval("&", &[]).unwrap_err().message.contains("无法识别"));
    }

    #[test]
    fn reports_non_integer_macro_values() {
        let error = eval("TEXT", &[("TEXT", "\"abc\"")]).unwrap_err();
        assert!(error.message.contains("不是整数常量"), "{}", error.message);
        let error = eval("EMPTY", &[("EMPTY", "")]).unwrap_err();
        assert!(error.message.contains("不是整数常量"), "{}", error.message);
    }

    #[test]
    fn reports_overflowing_literals() {
        let error = eval("99999999999999999999999999", &[]).unwrap_err();
        assert!(error.message.contains("超出"), "{}", error.message);
    }

    #[test]
    fn short_circuit_shaped_expressions_evaluate() {
        let pairs = [("A", "1"), ("B", "0")];
        assert_eq!(eval("A || !B", &pairs), Ok(1));
        assert_eq!(eval("A && !B", &pairs), Ok(1));
        assert_eq!(eval("!A && B", &pairs), Ok(0));
    }
}
