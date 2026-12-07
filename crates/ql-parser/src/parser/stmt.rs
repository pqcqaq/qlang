use ql_ast::{Block, Expr, ExprKind, Stmt, StmtKind};
use ql_lexer::TokenKind;

use super::Parser;

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Block, ()> {
        self.enter_nesting("block")?;
        let result = self.parse_block_inner();
        self.exit_nesting();
        result
    }

    /// Parse one block; nesting is checked by [`Parser::parse_block`].
    fn parse_block_inner(&mut self) -> Result<Block, ()> {
        let start = self.current_start();
        self.expect(TokenKind::LBrace, "expected `{` to start block")?;
        let mut statements = Vec::new();
        let mut tail = None;

        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            if self.at(TokenKind::Let) || self.at(TokenKind::Var) {
                let stmt_start = self.current_start();
                let mutable = self.eat(TokenKind::Var);
                if !mutable {
                    self.expect(TokenKind::Let, "expected `let` or `var`")?;
                }
                let pattern = self.parse_pattern()?;
                let ty = if self.eat(TokenKind::Colon) {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(TokenKind::Eq, "expected `=` after pattern")?;
                let value = self.parse_expr()?;
                self.eat(TokenKind::Semi);
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Let {
                        mutable,
                        pattern,
                        ty,
                        value,
                    },
                ));
                continue;
            }

            if self.eat(TokenKind::Return) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                let value = if self.can_start_expr() {
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                self.eat(TokenKind::Semi);
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Return(value),
                ));
                continue;
            }

            if self.eat(TokenKind::Defer) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                let expr = self.parse_expr()?;
                self.eat(TokenKind::Semi);
                statements.push(Stmt::new(self.span_from(stmt_start), StmtKind::Defer(expr)));
                continue;
            }

            if self.eat(TokenKind::Break) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                self.eat(TokenKind::Semi);
                statements.push(Stmt::new(self.span_from(stmt_start), StmtKind::Break));
                continue;
            }

            if self.eat(TokenKind::Continue) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                self.eat(TokenKind::Semi);
                statements.push(Stmt::new(self.span_from(stmt_start), StmtKind::Continue));
                continue;
            }

            if self.eat(TokenKind::While) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                let condition = self.parse_head_expr()?;
                let body = self.parse_block()?;
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::While { condition, body },
                ));
                continue;
            }

            if self.eat(TokenKind::Loop) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                let body = self.parse_block()?;
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Loop { body },
                ));
                continue;
            }

            if self.eat(TokenKind::For) {
                let stmt_start = self.tokens[self.idx.saturating_sub(1)].span.start;
                let is_await = false;
                if self.at(TokenKind::LegacyAwait) {
                    let span = self.current().span;
                    self.bump();
                    self.error_at(
                        span,
                        "`for await` was removed from the language: iterate the container directly and call `task.join()` inside the loop body",
                    );
                }
                let pattern = self.parse_pattern()?;
                self.expect(TokenKind::In, "expected `in` in `for` loop")?;
                let iterable = self.parse_head_expr()?;
                let body = self.parse_block()?;
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::For {
                        is_await,
                        pattern,
                        iterable,
                        body,
                    },
                ));
                continue;
            }

            let stmt_start = self.current_start();
            let expr = self.parse_expr()?;
            if self.eat(TokenKind::Semi) {
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Expr {
                        expr,
                        terminated: true,
                    },
                ));
            } else if self.at(TokenKind::RBrace) {
                tail = Some(Box::new(expr));
                break;
            } else if is_block_shaped_expr(&expr) || self.starts_statement() {
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Expr {
                        expr,
                        terminated: false,
                    },
                ));
            } else {
                self.error_here("expected `;` or end of block");
                self.guard_cascade_here();
                statements.push(Stmt::new(
                    self.span_from(stmt_start),
                    StmtKind::Expr {
                        expr,
                        terminated: false,
                    },
                ));
            }
        }

        self.expect(TokenKind::RBrace, "expected `}` after block")?;
        Ok(Block {
            span: self.span_from(start),
            statements,
            tail,
        })
    }

    fn starts_statement(&self) -> bool {
        if matches!(self.current().kind, TokenKind::Ident | TokenKind::SelfKw) {
            // An identifier can never continue the expression that just ended, so an
            // identifier-headed place is a statement head. It is only allowed to be
            // one without a `;` when it is a call or an index, which cannot be a
            // value anyone is about to use; a bare name stays a value statement and
            // still needs its `;`.
            return self.starts_assignment() || self.starts_call_or_index();
        }
        matches!(
            self.current().kind,
            TokenKind::Let
                | TokenKind::Var
                | TokenKind::Return
                | TokenKind::Defer
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::While
                | TokenKind::Loop
                | TokenKind::For
                | TokenKind::If
                | TokenKind::Match
                | TokenKind::Unsafe
                | TokenKind::LBrace
        )
    }

    /// Recognize a place followed by `=` (an assignment statement head), such as
    /// `a = 1` or `self.items[0] = 1`, so that the statement before it ends
    /// instead of swallowing the assignment as a binary operand of that value.
    fn starts_assignment(&self) -> bool {
        let mut offset = 1;
        loop {
            match self.nth_kind(offset) {
                TokenKind::Dot => {
                    if !matches!(
                        self.nth_kind(offset + 1),
                        TokenKind::Ident | TokenKind::SelfKw
                    ) {
                        return false;
                    }
                    offset += 2;
                }
                TokenKind::LBracket => {
                    let mut depth = 0usize;
                    loop {
                        match self.nth_kind(offset) {
                            TokenKind::LBracket => depth += 1,
                            TokenKind::RBracket => {
                                if depth == 0 {
                                    return false;
                                }
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            TokenKind::Eof => return false,
                            _ => {}
                        }
                        offset += 1;
                    }
                    offset += 1;
                }
                TokenKind::Eq => return true,
                _ => return false,
            }
        }
    }

    /// Recognize a place followed by a postfix that makes the whole expression a
    /// call or an index — `first(` , `h.touch(` , `values[0]` — so a
    /// `;`-less statement may start there. A bare name or a plain field access
    /// stays a value statement and still needs its `;`, because the next
    /// expression may be its operand.
    fn starts_call_or_index(&self) -> bool {
        let mut offset = 1;
        loop {
            match self.nth_kind(offset) {
                TokenKind::LParen | TokenKind::LBracket => return true,
                TokenKind::Dot => {
                    if !matches!(
                        self.nth_kind(offset + 1),
                        TokenKind::Ident | TokenKind::SelfKw
                    ) {
                        return false;
                    }
                    offset += 2;
                }
                _ => return false,
            }
        }
    }

    fn can_start_expr(&self) -> bool {
        matches!(
            self.current().kind,
            TokenKind::Ident
                | TokenKind::SelfKw
                | TokenKind::Int
                | TokenKind::String
                | TokenKind::FormatString
                | TokenKind::TrueKw
                | TokenKind::FalseKw
                | TokenKind::NoneKw
                | TokenKind::If
                | TokenKind::Match
                | TokenKind::LBrace
                | TokenKind::LBracket
                | TokenKind::LParen
                | TokenKind::Unsafe
                | TokenKind::MoveKw
                | TokenKind::LegacyAwait
                | TokenKind::LegacySpawn
                | TokenKind::Bang
                | TokenKind::Tilde
                | TokenKind::Minus
        )
    }
}

/// Expressions that end with their own `}` are complete statements and need no
/// `;` after them, unlike value expressions.
fn is_block_shaped_expr(expr: &Expr) -> bool {
    // `scope { .. }` 是块状表达式，和 `unsafe`/`if`/`match` 一样可以不加分号独立成句；
    // `go f()` 则是普通语句，仍和其他调用语句一样需要分号。
    matches!(
        expr.kind,
        ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Scope(_)
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
    )
}
