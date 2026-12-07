use ql_ast::{Pattern, PatternField, PatternKind};
use ql_lexer::TokenKind;

use super::{Parser, is_binding_name};

impl Parser {
    pub(super) fn parse_pattern(&mut self) -> Result<Pattern, ()> {
        self.enter_nesting("pattern")?;
        let result = self.parse_or_pattern();
        self.exit_nesting();
        result
    }

    /// 或模式：`p1 | p2 | ...`。
    ///
    /// 顶层模式先解析一个分支，只有看到 `|` 才把结果包装成 [`PatternKind::Or`]，
    /// 这样不支持 or 的调用点（如闭包参数）也能识别出「这里是或模式」并报出
    /// 自己的诊断，而不是退化成难以阅读的语法错误。HIR 降级阶段再把 match 分支
    /// 顶层的每个备选展开成独立的 HIR 分支，MIR 分派时按书写顺序短路。
    fn parse_or_pattern(&mut self) -> Result<Pattern, ()> {
        let first = self.parse_pattern_inner()?;
        if !self.eat(TokenKind::Pipe) {
            return Ok(first);
        }
        let start = first.span.start;
        let mut alternatives = vec![first];
        loop {
            alternatives.push(self.parse_pattern_inner()?);
            if !self.eat(TokenKind::Pipe) {
                break;
            }
        }
        Ok(Pattern::new(
            self.span_from(start),
            PatternKind::Or(alternatives),
        ))
    }

    /// Parse one pattern; nesting is checked by [`Parser::parse_pattern`].
    fn parse_pattern_inner(&mut self) -> Result<Pattern, ()> {
        let start = self.current_start();
        match self.current().kind {
            // 区间模式：`0..10` / `0..` / `..10`（半开区间 [start, end)）。
            // 只接受整数常量端点；端点缺省表示该侧不设界。
            TokenKind::Int => {
                let token = self.bump();
                if self.eat(TokenKind::DotDot) {
                    let end = if self.at(TokenKind::Int) {
                        Some(self.bump().text)
                    } else {
                        None
                    };
                    return Ok(Pattern::new(
                        self.span_from(start),
                        PatternKind::Range {
                            start: Some(token.text),
                            end,
                        },
                    ));
                }
                return Ok(Pattern::new(token.span, PatternKind::Integer(token.text)));
            }
            TokenKind::DotDot => {
                self.bump();
                let end = self
                    .expect(TokenKind::Int, "expected integer after `..` in range pattern")?
                    .text;
                return Ok(Pattern::new(
                    self.span_from(start),
                    PatternKind::Range {
                        start: None,
                        end: Some(end),
                    },
                ));
            }
            TokenKind::String => {
                let token = self.bump();
                return Ok(Pattern::new(token.span, PatternKind::String(token.text)));
            }
            TokenKind::TrueKw => {
                self.bump();
                return Ok(Pattern::new(self.span_from(start), PatternKind::Bool(true)));
            }
            TokenKind::FalseKw => {
                self.bump();
                return Ok(Pattern::new(
                    self.span_from(start),
                    PatternKind::Bool(false),
                ));
            }
            TokenKind::NoneKw => {
                self.bump();
                return Ok(Pattern::new(
                    self.span_from(start),
                    PatternKind::NoneLiteral,
                ));
            }
            _ => {}
        }

        if self.eat(TokenKind::Underscore) {
            return Ok(Pattern::new(self.span_from(start), PatternKind::Wildcard));
        }

        if self.eat(TokenKind::LParen) {
            let mut patterns = Vec::new();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                patterns.push(self.parse_pattern()?);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "expected `)` after tuple pattern")?;
            return Ok(Pattern::new(
                self.span_from(start),
                PatternKind::Tuple(patterns),
            ));
        }

        if self.eat(TokenKind::LBracket) {
            let mut patterns = Vec::new();
            while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
                patterns.push(self.parse_pattern()?);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBracket, "expected `]` after array pattern")?;
            return Ok(Pattern::new(
                self.span_from(start),
                PatternKind::Array(patterns),
            ));
        }

        let path = self.parse_path()?;
        if self.eat(TokenKind::LParen) {
            let mut items = Vec::new();
            while !self.at(TokenKind::RParen) && !self.at(TokenKind::Eof) {
                items.push(self.parse_pattern()?);
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "expected `)` after tuple-struct pattern")?;
            return Ok(Pattern::new(
                self.span_from(start),
                PatternKind::TupleStruct { path, items },
            ));
        }

        if self.eat(TokenKind::LBrace) {
            let mut fields = Vec::new();
            let mut has_rest = false;
            while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                if self.eat(TokenKind::DotDot) {
                    has_rest = true;
                    self.eat(TokenKind::Comma);
                    break;
                }
                let name = self.expect_ident_token("expected pattern field")?;
                let pattern = if self.eat(TokenKind::Colon) {
                    Some(Box::new(self.parse_pattern()?))
                } else {
                    None
                };
                fields.push(PatternField {
                    name: name.text,
                    name_span: name.span,
                    pattern,
                });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBrace, "expected `}` after struct pattern")?;
            return Ok(Pattern::new(
                self.span_from(start),
                PatternKind::Struct {
                    path,
                    fields,
                    has_rest,
                },
            ));
        }

        if path.segments.len() == 1 && is_binding_name(&path.segments[0]) {
            return Ok(Pattern::new(
                self.span_from(start),
                PatternKind::Name(path.segments.into_iter().next().unwrap()),
            ));
        }

        Ok(Pattern::new(self.span_from(start), PatternKind::Path(path)))
    }
}
