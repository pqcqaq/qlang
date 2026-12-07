mod expr;
mod item;
mod pattern;
mod stmt;

use ql_ast::{Expr, ExprKind, Module, PackageDecl, Path, UseDecl, UseItem};
use ql_lexer::{Token, TokenKind, lex};
use ql_span::Span;

use crate::ParseError;

/// Parse a source file into the current AST module representation.
pub fn parse_source(source: &str) -> Result<Module, Vec<ParseError>> {
    parse_with_mode(source, ParseMode::Source)
}

/// Parse a `.qi` interface module into the current AST representation.
pub fn parse_interface_source(source: &str) -> Result<Module, Vec<ParseError>> {
    parse_with_mode(source, ParseMode::Interface)
}

fn parse_with_mode(source: &str, mode: ParseMode) -> Result<Module, Vec<ParseError>> {
    match parse_on_parser_stack(|| parse_with_mode_inner(source, mode)) {
        Some(module) => module,
        // Could not reserve a parser thread; retry on the caller's stack so an
        // environment failure is not reported as an input error.
        None => parse_with_mode_inner(source, mode),
    }
}

/// Stack reservation for the recursive-descent parse.
///
/// [`MAX_NESTING_DEPTH`] bounds how deep the parser recurses, but the frames of
/// a single nesting level are large in unoptimized builds: measured on x86_64
/// debug, one nested expression costs ~20 KiB and one nested block ~35 KiB, so
/// input the parser is supposed to *accept* can still need several MiB.
/// A Windows process' main thread only gets a 1 MiB reservation (and tests run
/// on similarly sized threads), so a caller cannot be assumed to have enough.
/// Parsing therefore happens on a thread with an explicit reservation, which
/// makes the crash threshold independent of the caller's stack; the depth guard
/// keeps the worst case far below it (64 levels x ~40 KiB < 3 MiB).
///
/// Returns `None` only when the thread could not be created.
fn parse_on_parser_stack<T: Send>(body: impl FnOnce() -> T + Send) -> Option<T> {
    const PARSER_STACK_SIZE: usize = 8 * 1024 * 1024;

    std::thread::scope(|scope| {
        let spawned = std::thread::Builder::new()
            .name("ql-parser".to_owned())
            .stack_size(PARSER_STACK_SIZE)
            .spawn_scoped(scope, body);
        match spawned {
            Ok(handle) => match handle.join() {
                Ok(result) => Some(result),
                // Preserve normal panic behaviour (and `catch_unwind` based
                // callers) instead of swallowing a parser bug.
                Err(payload) => std::panic::resume_unwind(payload),
            },
            Err(_) => None,
        }
    })
}

fn parse_with_mode_inner(source: &str, mode: ParseMode) -> Result<Module, Vec<ParseError>> {
    let (tokens, lex_errors) = lex(source);
    if !lex_errors.is_empty() {
        return Err(lex_errors
            .into_iter()
            .map(|error| ParseError {
                message: error.message,
                span: error.span,
            })
            .collect());
    }

    Parser::new(tokens, mode).parse_module()
}

/// An interface artifact is what another package sees, so every type it declares
/// belongs to the package that publishes it: a consumer's checker must treat the
/// declaration as `extern` and enforce the field visibility the interface kept.
fn mark_interface_type_declaration(item: &mut ql_ast::Item) {
    match &mut item.kind {
        ql_ast::ItemKind::Struct(struct_decl) => struct_decl.is_extern = true,
        ql_ast::ItemKind::Enum(enum_decl) => enum_decl.is_extern = true,
        _ => {}
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseMode {
    Source,
    Interface,
}

/// Recursion budget for one nested syntactic construct.
///
/// The parser is a hand-written recursive descent: every nesting level of an
/// expression, type, pattern or block adds stack frames. Real programs stay far
/// below this, but a machine-generated or hostile file can nest tens of
/// thousands of delimiters, which would overflow the stack and abort the whole
/// process (a stack overflow cannot be caught). Crossing the limit produces an
/// ordinary spanned diagnostic instead.
const MAX_NESTING_DEPTH: usize = 64;

struct Parser {
    tokens: Vec<Token>,
    mode: ParseMode,
    idx: usize,
    errors: Vec<ParseError>,
    /// Current syntactic nesting depth, guarded by [`MAX_NESTING_DEPTH`].
    nesting_depth: usize,
    /// Token where recovery just reported a problem. The next diagnostic at the
    /// same offset is a cascade of that one and is dropped.
    cascade_guard: Option<Span>,
}

impl Parser {
    fn new(tokens: Vec<Token>, mode: ParseMode) -> Self {
        Self {
            tokens,
            mode,
            idx: 0,
            errors: Vec::new(),
            nesting_depth: 0,
            cascade_guard: None,
        }
    }

    /// Enter one level of a recursive syntactic construct, or report that the
    /// input nests deeper than the parser is willing to recurse into.
    fn enter_nesting(&mut self, construct: &str) -> Result<(), ()> {
        if self.nesting_depth >= MAX_NESTING_DEPTH {
            self.error_here(&format!(
                "{construct} is nested too deeply (limit {MAX_NESTING_DEPTH}); simplify the input"
            ));
            return Err(());
        }
        self.nesting_depth += 1;
        Ok(())
    }

    fn exit_nesting(&mut self) {
        self.nesting_depth = self.nesting_depth.saturating_sub(1);
    }

    fn is_interface_mode(&self) -> bool {
        matches!(self.mode, ParseMode::Interface)
    }

    fn parse_module(mut self) -> Result<Module, Vec<ParseError>> {
        let package = if self.at(TokenKind::Package) {
            match self.parse_package_decl() {
                Ok(package) => Some(package),
                Err(()) => return Err(self.errors),
            }
        } else {
            None
        };

        let mut uses = Vec::new();
        while self.at(TokenKind::Use) {
            match self.parse_use_decl() {
                Ok(use_decl) => uses.push(use_decl),
                Err(()) => return Err(self.errors),
            }
        }

        let mut items = Vec::new();
        while !self.at(TokenKind::Eof) {
            match self.parse_item() {
                Some(mut item) => {
                    if self.mode == ParseMode::Interface {
                        mark_interface_type_declaration(&mut item);
                    }
                    items.push(item)
                }
                None => self.synchronize_item(),
            }
        }

        if self.errors.is_empty() {
            Ok(Module {
                package,
                uses,
                items,
            })
        } else {
            Err(self.errors)
        }
    }

    fn parse_package_decl(&mut self) -> Result<PackageDecl, ()> {
        self.expect(TokenKind::Package, "expected `package` declaration")?;
        let path = self.parse_path()?;
        Ok(PackageDecl { path })
    }

    fn parse_use_decl(&mut self) -> Result<UseDecl, ()> {
        self.expect(TokenKind::Use, "expected `use` declaration")?;
        let prefix = self.parse_path()?;

        let group = if self.eat(TokenKind::Dot) {
            self.expect(TokenKind::LBrace, "expected `{` after `.` in grouped use")?;
            let mut items = Vec::new();
            while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                let name = self.expect_ident_token("expected imported symbol name")?;
                let alias = if self.eat(TokenKind::As) {
                    Some(self.expect_ident_token("expected alias name after `as`")?)
                } else {
                    None
                };
                items.push(UseItem {
                    name: name.text,
                    name_span: name.span,
                    alias: alias.as_ref().map(|token| token.text.clone()),
                    alias_span: alias.as_ref().map(|token| token.span),
                });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBrace, "expected `}` to close grouped use")?;
            Some(items)
        } else {
            None
        };

        let alias = if self.eat(TokenKind::As) {
            Some(self.expect_ident_token("expected alias name after `as`")?)
        } else {
            None
        };

        Ok(UseDecl {
            prefix,
            group,
            alias: alias.as_ref().map(|token| token.text.clone()),
            alias_span: alias.as_ref().map(|token| token.span),
        })
    }

    fn parse_path(&mut self) -> Result<Path, ()> {
        let first = self.expect_ident_token("expected identifier path segment")?;
        let mut segments = vec![first.text];
        let mut segment_spans = vec![first.span];
        while self.at(TokenKind::Dot) && self.nth_kind(1) == TokenKind::Ident {
            self.bump();
            let segment = self.expect_ident_token("expected identifier after `.`")?;
            segments.push(segment.text);
            segment_spans.push(segment.span);
        }
        Ok(Path::with_spans(segments, segment_spans))
    }

    fn synchronize_item(&mut self) {
        while !self.at(TokenKind::Eof) {
            if matches!(
                self.current().kind,
                TokenKind::Pub
                    | TokenKind::LegacyAsync
                    | TokenKind::Unsafe
                    | TokenKind::Fn
                    | TokenKind::Const
                    | TokenKind::Static
                    | TokenKind::Type
                    | TokenKind::Opaque
                    | TokenKind::Struct
                    | TokenKind::Data
                    | TokenKind::Enum
                    | TokenKind::Trait
                    | TokenKind::Impl
                    | TokenKind::Extend
                    | TokenKind::Extern
            ) {
                break;
            }
            self.bump();
        }
    }

    fn expect(&mut self, kind: TokenKind, message: &str) -> Result<Token, ()> {
        if self.at(kind) {
            Ok(self.bump())
        } else {
            // Name the token that was found so a reader does not have to count
            // columns from the message alone to see what went wrong.
            let found = self.describe_current_token();
            self.error_here(&format!("{message}, found {found}"));
            Err(())
        }
    }

    /// Human-readable form of the current token for "found ..." suffixes.
    fn describe_current_token(&self) -> String {
        let token = self.current();
        if token.kind == TokenKind::Eof {
            return "end of file".into();
        }
        match token.kind {
            TokenKind::String | TokenKind::FormatString => "a string literal".into(),
            TokenKind::Int => format!("integer literal `{}`", token.text),
            TokenKind::Ident => format!("`{}`", token.text),
            _ => {
                if token.text.is_empty() {
                    format!("{:?}", token.kind)
                } else {
                    format!("`{}`", token.text)
                }
            }
        }
    }

    fn expect_ident_token(&mut self, message: &str) -> Result<Token, ()> {
        if self.at(TokenKind::Ident) {
            return Ok(self.bump());
        }
        if self.at(TokenKind::Data) {
            // `data` is reserved for `data struct`, so it reaches this error
            // position whenever someone tries to use it as a name. Say what
            // the keyword is for instead of the generic "expected ... name".
            //
            // The token is consumed before returning so item-level recovery
            // does not read the same keyword as the start of a `data struct`
            // item and report a second, misleading error.
            let message = format!(
                "{message}, found reserved keyword `data`: `data` starts a `data struct` \
                 declaration, so it cannot be used as a name here; rename it or write it as \
                 an escaped identifier"
            );
            self.error_here(&message);
            self.bump();
            return Err(());
        }
        self.error_here(message);
        Err(())
    }

    fn error_here(&mut self, message: &str) {
        self.push_error(self.current().span, message);
    }

    fn error_at(&mut self, span: ql_span::Span, message: &str) {
        self.push_error(span, message);
    }

    /// Record a diagnostic, dropping a cascade that repeats the offset recovery
    /// just reported. Without this one malformed token can produce two errors at
    /// the same span (the recovery error and the failed re-parse of the same
    /// token).
    fn push_error(&mut self, span: Span, message: &str) {
        if let Some(guarded) = self.cascade_guard.take()
            && guarded == span
        {
            return;
        }
        self.errors.push(ParseError {
            message: message.into(),
            span,
        });
    }

    /// Remember that recovery already reported the current token, so a second
    /// diagnostic at this exact offset is suppressed as a cascade.
    fn guard_cascade_here(&mut self) {
        self.cascade_guard = Some(self.current().span);
    }

    /// `go` / `scope` 是上下文关键字：只在具体语法位置按关键字解释，词法层仍是
    /// 普通标识符。这样老代码里叫 `scope` 的方法名（如 `ping.scope(true)`）继续有效。
    fn at_word(&self, word: &str) -> bool {
        self.current().kind == TokenKind::Ident && self.current().text == word
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.current().kind == kind
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn nth_kind(&self, offset: usize) -> TokenKind {
        self.tokens
            .get(self.idx + offset)
            .map(|token| token.kind)
            .unwrap_or(TokenKind::Eof)
    }

    fn current(&self) -> &Token {
        &self.tokens[self.idx.min(self.tokens.len().saturating_sub(1))]
    }

    fn bump(&mut self) -> Token {
        let token = self.current().clone();
        if !self.at(TokenKind::Eof) {
            self.idx += 1;
        }
        token
    }

    fn current_start(&self) -> usize {
        self.current().span.start
    }

    fn previous_end(&self) -> usize {
        self.tokens
            .get(self.idx.saturating_sub(1))
            .map(|token| token.span.end)
            .unwrap_or_else(|| self.current().span.start)
    }

    fn span_from(&self, start: usize) -> Span {
        Span::new(start, self.previous_end())
    }
}

fn expr_to_path(expr: &Expr) -> Option<Path> {
    match &expr.kind {
        ExprKind::Name(name) => Some(Path::with_spans(vec![name.clone()], vec![expr.span])),
        ExprKind::Member {
            object,
            field,
            field_span,
        } => {
            let mut path = expr_to_path(object)?;
            path.segments.push(field.clone());
            path.segment_spans.push(*field_span);
            Some(path)
        }
        _ => None,
    }
}

fn is_binding_name(name: &str) -> bool {
    name.chars()
        .next()
        .map(|ch| ch == '_' || ch.is_lowercase())
        .unwrap_or(false)
}
