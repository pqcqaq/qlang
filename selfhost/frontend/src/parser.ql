// Self-hosted parser skeleton (B1 P1).
//
// This file is the parser stage of the self-hosted frontend: it turns the L3
// `LexOutput` token stream into an A0 arena (`src/ast.ql`) through the arena
// wrappers, and it owns the parts every later parser slice reuses:
//
//   * cursor        - `pos` over the token stream with `peek`/`bump`/`expect`/
//                     `check`, skipping the trivia and error channels because
//                     those live in their own vectors of `LexOutput`;
//   * errors        - bounded diagnostics (32 max). Past the cap the parser
//                     sets an overflow flag and stops growing the list; it only
//                     records span + code + message text, never a rendered
//                     QLFE record (that is dump's job);
//   * cascade_guard - a repeated diagnostic at the exact span the recovery just
//                     reported is dropped, so one malformed token does not
//                     count twice;
//   * nesting64     - recursion depth cap of 64 (`PARSER_MAX_NESTING_DEPTH`):
//                     the deepest frame reports one diagnostic and scans the
//                     rest of the construct iteratively instead of recursing;
//   * synchronize   - item-level recovery to the next top-level item keyword;
//   * mark/reset    - a save point over token pos, error count, overflow flag
//                     and nesting depth, for the P2 backtracking work.
//
// Scope of P1 (`parse_module(mode)`):
//
//   * `mode = full`        - package / use / const / static / type / opaque /
//                            extern block, plus fn with signature and a body
//                            skipped by token balance (statements are P2b);
//   * `mode = interface`   - the same, but a function body is optional.
//
// Item kinds P2a does not model yet (struct, data struct, enum, trait, impl,
// extend) are still skipped by token balance and produce no arena node. The
// payload children P2a cannot build either (type expressions, initializers,
// generic parameters, extern function signatures) are skipped with the item
// node still recorded; P3 fills those children in. Nothing here ever panics:
// every loop that can stall forces progress, and the item driver has an
// explicit guard counter.
//
// The state lives behind a `*mut U8` handle, exactly like the arena, so the
// package root (`src/lib.ql`) can re-export the surface and `ql test` can drive
// it from another package.

package selfhost.frontend.parser

use selfhost.frontend.ast.AstNodeKind as AstNodeKind
use selfhost.frontend.ast.{arena_new as ast_arena_new, arena_node_add_flag as ast_arena_node_add_flag, arena_node_new as ast_arena_node_new, arena_node_push_child as ast_arena_node_push_child, arena_node_set_aux_span as ast_arena_node_set_aux_span, arena_node_set_detail as ast_arena_node_set_detail, arena_node_set_name as ast_arena_node_set_name, arena_node_set_span as ast_arena_node_set_span, arena_node_set_text as ast_arena_node_set_text, arena_release as ast_arena_release, flag_async as ast_flag_async, flag_opaque as ast_flag_opaque, flag_public as ast_flag_public, flag_unsafe as ast_flag_unsafe, level_kind_index as ast_kind_index}
use selfhost.frontend.lexer.LexOutput as LexOutput
use selfhost.frontend.lexer.lex_new as lex_new
use selfhost.frontend.token.{Token as Token, TokenKind as TokenKind, eof_token as token_eof_token, token_kind_name as token_kind_name}
use std.array.Vec as Vec
use std.io.free_string as free_string
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.option.Option as Option
use std.out.Line as Line
use std.out.line_new as line_new
use std.string.String.{len, view}
use std.string.StringView as StringView
use std.string.StringView.{copy}

// ---- bounds ---------------------------------------------------------------

/// Maximum number of stored parse diagnostics; one more is only a flag.
const PARSER_ERROR_CAP: Int = 32
/// Maximum recursion depth of the parser (the reference parser uses the same).
const PARSER_MAX_NESTING_DEPTH: Int = 64
/// Maximum item iterations before the driver gives up (always terminates).
const PARSER_ITEM_GUARD: Int = 4096

// ---- diagnostic codes -----------------------------------------------------

const PARSER_ERR_PACKAGE: Int = 1

const PARSER_ERR_USE: Int = 2

const PARSER_ERR_PATH: Int = 3

const PARSER_ERR_FUNCTION_NAME: Int = 4

const PARSER_ERR_GENERICS: Int = 5

const PARSER_ERR_PARAMS: Int = 6

const PARSER_ERR_RETURN_TYPE: Int = 7

const PARSER_ERR_WHERE: Int = 8

const PARSER_ERR_BODY: Int = 9

const PARSER_ERR_BLOCK_END: Int = 10

const PARSER_ERR_ASYNC: Int = 11

const PARSER_ERR_ITEM_MODIFIER: Int = 12

const PARSER_ERR_ITEM: Int = 13

const PARSER_ERR_NESTING: Int = 14

const PARSER_ERR_BUDGET: Int = 15

const PARSER_ERR_GLOBAL: Int = 16

const PARSER_ERR_TYPE_ALIAS: Int = 17

const PARSER_ERR_EXTERN: Int = 18

// ---- records --------------------------------------------------------------

/// One stored parse diagnostic: source span, a stable code and a message id
/// into `ParseState.state_message_pool`.
pub struct ParseError {
    error_start: Int,
    error_end: Int,
    error_code: Int,
    error_message: Int,
}

/// A save point handed to P2 for backtracking.
pub struct ParseMark {
    mark_pos: Int,
    mark_errors: Int,
    mark_overflow: Bool,
    mark_depth: Int,
}

/// The whole parser state; owned by `*mut U8` (see `parser_new`).
pub struct ParseState {
    state_started: Bool,
    state_interface: Bool,
    state_source: String,
    state_lex: LexOutput,
    state_arena: *mut U8,
    state_pos: Int,
    state_depth: Int,
    state_max_depth: Int,
    state_guard_hits: Int,
    state_overflow: Bool,
    state_lex_failed: Bool,
    state_aborted: Bool,
    state_budget_exhausted: Bool,
    state_cascade_active: Bool,
    state_cascade_start: Int,
    state_cascade_end: Int,
    state_package: Int,
    state_errors: Vec[ParseError],
    state_message_pool: Vec[String],
    state_marks: Vec[ParseMark],
    state_uses: Vec[Int],
    state_items: Vec[Int],
}

// ---- handle helpers -------------------------------------------------------

fn state_read(handle: *mut U8) -> ParseState {
    let typed: *mut ParseState = unsafe {
        handle as *mut ParseState
    }
    let value: ParseState = unsafe {
        *typed
    }
    return value
}

fn state_write(handle: *mut U8, value: ParseState) -> Void {
    let typed: *mut ParseState = unsafe {
        handle as *mut ParseState
    }
    unsafe {
        *typed = value;
    }
    return
}

// ---- helpers over vectors -------------------------------------------------

fn vector_int_at(values: Vec[Int], index: Int) -> Int {
    let slot: *mut Int = values.get(index)
    let empty: *mut Int = none
    if slot == empty {
        return 0
    }
    return unsafe {
        *slot
    }
}

fn parse_error_at(values: Vec[ParseError], index: Int) -> ParseError {
    let slot: *mut ParseError = values.get(index)
    let empty: *mut ParseError = none
    if slot == empty {
        return ParseError { error_start: 0, error_end: 0, error_code: 0, error_message: 0 }
    }
    return unsafe {
        *slot
    }
}

fn parse_mark_at(values: Vec[ParseMark], index: Int) -> ParseMark {
    let slot: *mut ParseMark = values.get(index)
    let empty: *mut ParseMark = none
    if slot == empty {
        return ParseMark { mark_pos: 0, mark_errors: 0, mark_overflow: false, mark_depth: 0 }
    }
    return unsafe {
        *slot
    }
}

fn empty_string() -> String {
    var builder: Line = line_new()
    return builder.finish()
}

// ---- construction / teardown ---------------------------------------------

/// Allocate a parser over a private copy of `source`.
///
/// `interface_mode` selects `parse_module(interface)`: a function body is
/// optional. The caller still owns `source`; the parser copies it, so freeing
/// the argument afterwards is safe.
pub fn parser_new(source: String, interface_mode: Bool) -> *mut U8 {
    let raw: *mut U8 = alloc_bytes(sizeof(ParseState))
    let empty: *mut U8 = none
    if raw == empty {
        return empty
    }
    let owned_source: String = view(source).copy()
    let lex: LexOutput = lex_new()
    let arena: *mut U8 = ast_arena_new()
    let state: ParseState = ParseState { state_started: false, state_interface: interface_mode, state_source: owned_source, state_lex: lex, state_arena: arena, state_pos: 0, state_depth: 0, state_max_depth: 0, state_guard_hits: 0, state_overflow: false, state_lex_failed: false, state_aborted: false, state_budget_exhausted: false, state_cascade_active: false, state_cascade_start: 0, state_cascade_end: 0, state_package: 0 - 1, state_errors: Vec.new(0), state_message_pool: Vec.new(0), state_marks: Vec.new(0), state_uses: Vec.new(0), state_items: Vec.new(0) }
    state_write(raw, state)
    return raw
}

/// Release the parser, its token stream, its arena and every owned string.
pub fn parser_free(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let state: ParseState = state_read(handle)
    let released_arena: Int = ast_arena_release(state.state_arena)
    let lex: LexOutput = state.state_lex
    lex.free()
    let pool: Vec[String] = state.state_message_pool
    var index: Int = 0
    while index < pool.len() {
        let slot: *mut String = pool.get(index)
        let no_slot: *mut String = none
        if slot != no_slot {
            let owned: String = unsafe {
                *slot
            }
            let freed: Int = free_string(owned)
        }
        index = index + 1
    }
    pool.free()
    let errors: Vec[ParseError] = state.state_errors
    errors.free()
    let marks: Vec[ParseMark] = state.state_marks
    marks.free()
    let uses: Vec[Int] = state.state_uses
    uses.free()
    let items: Vec[Int] = state.state_items
    items.free()
    let owned_source: String = state.state_source
    let freed_source: Int = free_string(owned_source)
    let released: Int = release_bytes(handle)
    return released
}

// ---- the parser -----------------------------------------------------------

impl ParseState {
    // ---- cursor -----------------------------------------------------------

    fn token_at_index(&self, index: Int) -> Token {
        let lex: LexOutput = self.state_lex
        let count: Int = lex.token_count()
        if count <= 0 {
            return token_eof_token(0)
        }
        var slot: Int = index
        if slot < 0 {
            slot = 0
        }
        if slot >= count {
            slot = count - 1
        }
        return lex.token_at(slot)
    }

    fn current(&self) -> Token {
        return self.token_at_index(self.state_pos)
    }

    fn current_start(&self) -> Int {
        let token: Token = self.current()
        return token.start()
    }

    fn current_end(&self) -> Int {
        let token: Token = self.current()
        return token.end()
    }

    fn token_start_at(&self, index: Int) -> Int {
        let token: Token = self.token_at_index(index)
        return token.start()
    }

    fn token_end_at(&self, index: Int) -> Int {
        let token: Token = self.token_at_index(index)
        return token.end()
    }

    /// End offset of the previously consumed token (the cursor position).
    fn previous_end(&self) -> Int {
        if self.state_pos > 0 {
            return self.token_end_at(self.state_pos - 1)
        }
        return self.current_start()
    }

    fn token_text_at(&self, index: Int) -> String {
        let source: String = self.state_source
        let view: StringView = view(source)
        let lex: LexOutput = self.state_lex
        return lex.token_text(view, index)
    }

    fn peek_kind(&self) -> TokenKind {
        let token: Token = self.current()
        return token.kind()
    }

    fn nth_kind(&self, offset: Int) -> TokenKind {
        let token: Token = self.token_at_index(self.state_pos + offset)
        return token.kind()
    }

    fn at(&self, kind: TokenKind) -> Bool {
        return self.peek_kind() == kind
    }

    fn at_eof(&self) -> Bool {
        return self.at(TokenKind.Eof)
    }

    fn bump(var self) -> Token {
        let token: Token = self.current()
        if token.kind() != TokenKind.Eof {
            self.state_pos = self.state_pos + 1
        }
        return token
    }

    fn eat(var self, kind: TokenKind) -> Bool {
        if self.at(kind) {
            let consumed: Token = self.bump()
            return true
        }
        return false
    }

    // ---- diagnostics ------------------------------------------------------

    /// Record `message` at `start..end`, bounded by `PARSER_ERROR_CAP`.
    fn push_error_span(var self, start: Int, end: Int, code: Int, message: String) -> Void {
        if self.state_cascade_active {
            self.state_cascade_active = false
            if self.state_cascade_start == start && self.state_cascade_end == end {
                let dropped: Int = free_string(message)
                return
            }
        }
        if self.state_overflow {
            let dropped: Int = free_string(message)
            return
        }
        var pool: Vec[String] = self.state_message_pool
        let interned: String = view(message).copy()
        let message_id: Int = pool.len()
        pool.push(interned)
        self.state_message_pool = pool
        var errors: Vec[ParseError] = self.state_errors
        errors.push(ParseError { error_start: start, error_end: end, error_code: code, error_message: message_id })
        let total: Int = errors.len()
        self.state_errors = errors
        let freed: Int = free_string(message)
        if total >= PARSER_ERROR_CAP {
            self.state_overflow = true
        }
        return
    }

    fn push_error_here(var self, code: Int, message: String) -> Void {
        let start: Int = self.current_start()
        let end: Int = self.current_end()
        self.push_error_span(start, end, code, message)
        return
    }

    /// Mark the span just recovered at, so a repeat diagnostic there is dropped.
    fn guard_cascade_here(var self) -> Void {
        self.state_cascade_active = true
        self.state_cascade_start = self.current_start()
        self.state_cascade_end = self.current_end()
        return
    }

    /// `message, found <current token>`, reported at the current token.
    fn fail_expected(var self, code: Int, base: String) -> Void {
        let found: String = self.describe_current_token()
        var builder: Line = line_new()
        let wrote_base: Int = builder.text(base)
        let wrote_sep: Int = builder.text(", found ")
        let wrote_found: Int = builder.text(found)
        let message: String = builder.finish()
        let freed_base: Int = free_string(base)
        let freed_found: Int = free_string(found)
        self.push_error_here(code, message)
        return
    }

    /// The reference parser's `describe_current_token` rendering.
    fn describe_current_token(&self) -> String {
        let kind: TokenKind = self.peek_kind()
        if kind == TokenKind.Eof {
            return "end of file"
        }
        if kind == TokenKind.String || kind == TokenKind.FormatString {
            return "a string literal"
        }
        let text: String = self.token_text_at(self.state_pos)
        if kind == TokenKind.Int {
            var builder: Line = line_new()
            let wrote_open: Int = builder.text("integer literal `")
            let wrote_text: Int = builder.text(text)
            let wrote_close: Int = builder.text("`")
            let description: String = builder.finish()
            let freed: Int = free_string(text)
            return description
        }
        if len(text) == 0 {
            let freed: Int = free_string(text)
            return token_kind_name(kind)
        }
        var builder: Line = line_new()
        let wrote_open: Int = builder.text("`")
        let wrote_text: Int = builder.text(text)
        let wrote_close: Int = builder.text("`")
        let description: String = builder.finish()
        let freed: Int = free_string(text)
        return description
    }

    // ---- expect -----------------------------------------------------------

    /// `expect(kind)`: consume it or report `base, found <token>`.
    fn expect(var self, kind: TokenKind, code: Int, base: String) -> Bool {
        if self.at(kind) {
            let consumed: Token = self.bump()
            let freed: Int = free_string(base)
            return true
        }
        self.fail_expected(code, base)
        return false
    }

    /// `expect_ident_token`: like `expect(Ident)` but with the reference wording
    /// (no `, found` suffix) and the reserved `data` keyword special case.
    fn expect_ident_bare(var self, code: Int, base: String) -> Bool {
        if self.at(TokenKind.Ident) {
            let consumed: Token = self.bump()
            let freed: Int = free_string(base)
            return true
        }
        if self.at(TokenKind.Data) {
            var builder: Line = line_new()
            let wrote_base: Int = builder.text(base)
            let wrote_tail: Int = builder.text(", found reserved keyword `data`: `data` starts a `data struct` declaration, so it cannot be used as a name here; rename it or write it as an escaped identifier")
            let message: String = builder.finish()
            let freed_base: Int = free_string(base)
            let error_start: Int = self.current_start()
            let error_end: Int = self.current_end()
            let consumed: Token = self.bump()
            self.push_error_span(error_start, error_end, code, message)
            return false
        }
        self.push_error_here(code, base)
        return false
    }

    /// `expect_ident_token` in a path: same wording, reported in place.
    fn expect_path_ident(var self, code: Int, base: String) -> Bool {
        if self.at(TokenKind.Ident) {
            let consumed: Token = self.bump()
            let freed: Int = free_string(base)
            return true
        }
        if self.at(TokenKind.Data) {
            self.expect_ident_bare(code, base)
            return false
        }
        self.fail_expected(code, base)
        return false
    }

    // ---- nesting ----------------------------------------------------------

    /// Enter one nesting level; at the cap report once and refuse to recurse.
    fn enter_nesting(var self, construct: String) -> Bool {
        if self.state_depth >= PARSER_MAX_NESTING_DEPTH {
            self.report_nesting(construct)
            return false
        }
        self.state_depth = self.state_depth + 1
        if self.state_depth > self.state_max_depth {
            self.state_max_depth = self.state_depth
        }
        let freed: Int = free_string(construct)
        return true
    }

    fn exit_nesting(var self) -> Void {
        if self.state_depth > 0 {
            self.state_depth = self.state_depth - 1
        }
        return
    }

    fn report_nesting(var self, construct: String) -> Void {
        var builder: Line = line_new()
        let wrote_construct: Int = builder.text(construct)
        let wrote_tail: Int = builder.text(" is nested too deeply (limit 64); simplify the input")
        let message: String = builder.finish()
        let freed: Int = free_string(construct)
        self.push_error_here(PARSER_ERR_NESTING, message)
        return
    }

    /// Consume a balanced brace pair iteratively: `depth` never grows the stack.
    fn skip_balanced_braces(var self) -> Void {
        var depth: Int = 0
        var started: Bool = false
        while !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if kind == TokenKind.LBrace {
                let consumed: Token = self.bump()
                depth = depth + 1
                started = true
            } else if kind == TokenKind.RBrace {
                let consumed: Token = self.bump()
                if depth > 0 {
                    depth = depth - 1
                }
                if started && depth == 0 {
                    return
                }
            } else {
                let consumed: Token = self.bump()
            }
        }
        return
    }

    /// Consume one balanced group of `{}` / `()` / `[]` starting at the cursor.
    fn skip_group(var self) -> Bool {
        let kind: TokenKind = self.peek_kind()
        if !(kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket) {
            return true
        }
        var depth: Int = 0
        while !self.at_eof() {
            let inner: TokenKind = self.peek_kind()
            if inner == TokenKind.LBrace || inner == TokenKind.LParen || inner == TokenKind.LBracket {
                let consumed: Token = self.bump()
                depth = depth + 1
            } else if inner == TokenKind.RBrace || inner == TokenKind.RParen || inner == TokenKind.RBracket {
                let consumed: Token = self.bump()
                depth = depth - 1
                if depth == 0 {
                    return true
                }
            } else {
                let consumed: Token = self.bump()
            }
        }
        return false
    }

    /// Skip a function body by token balance, with a 64-level recursion cap.
    ///
    /// `depth` is the explicit recursion budget; the global `state_depth` counter
    /// (used by the recursion-driven P2 parsers through `enter_nesting`) is kept
    /// in step so `parse_max_depth` reports the deepest construct seen.
    fn skip_block_tokens(var self, depth: Int) -> Bool {
        if depth >= PARSER_MAX_NESTING_DEPTH {
            self.report_nesting("block")
            self.skip_balanced_braces()
            return true
        }
        if !self.enter_nesting("block") {
            self.skip_balanced_braces()
            return true
        }
        let consumed_open: Token = self.bump()
        while !self.at_eof() {
            if self.at(TokenKind.LBrace) {
                let closed: Bool = self.skip_block_tokens(depth + 1)
                if !closed {
                    self.exit_nesting()
                    return false
                }
            } else if self.at(TokenKind.RBrace) {
                let consumed_close: Token = self.bump()
                self.exit_nesting()
                return true
            } else {
                let consumed: Token = self.bump()
            }
        }
        self.fail_expected(PARSER_ERR_BLOCK_END, "expected `}` to close block")
        self.exit_nesting()
        return false
    }

    // ---- recovery ---------------------------------------------------------

    /// True when the cursor is on a token that can start a top-level item.
    fn at_item_start(&self) -> Bool {
        let kind: TokenKind = self.peek_kind()
        if kind == TokenKind.Pub {
            return true
        }
        if kind == TokenKind.LegacyAsync {
            return true
        }
        if kind == TokenKind.Unsafe {
            return true
        }
        if kind == TokenKind.Fn {
            return true
        }
        if kind == TokenKind.Const {
            return true
        }
        if kind == TokenKind.Static {
            return true
        }
        if kind == TokenKind.Type {
            return true
        }
        if kind == TokenKind.Opaque {
            return true
        }
        if kind == TokenKind.Struct {
            return true
        }
        if kind == TokenKind.Data {
            return true
        }
        if kind == TokenKind.Enum {
            return true
        }
        if kind == TokenKind.Trait {
            return true
        }
        if kind == TokenKind.Impl {
            return true
        }
        if kind == TokenKind.Extend {
            return true
        }
        if kind == TokenKind.Extern {
            return true
        }
        if kind == TokenKind.Use {
            return true
        }
        return false
    }

    /// Item-level recovery: drop tokens until the next item keyword (`fn`,
    /// `struct`, `enum`, `impl`, `trait`, `extend`, `const`, `static`, `use`,
    /// `extern`, ...) or EOF, then mark the recovery point for the cascade guard.
    fn synchronize_item(var self) -> Void {
        while !self.at_eof() {
            if self.at_item_start() {
                break
            }
            let consumed: Token = self.bump()
        }
        self.guard_cascade_here()
        return
    }

    // ---- mark / reset -----------------------------------------------------

    fn push_mark(var self) -> Int {
        var marks: Vec[ParseMark] = self.state_marks
        let index: Int = marks.len()
        marks.push(ParseMark { mark_pos: self.state_pos, mark_errors: self.state_errors.len(), mark_overflow: self.state_overflow, mark_depth: self.state_depth })
        self.state_marks = marks
        return index
    }

    fn reset_to_mark(var self, mark_index: Int) -> Bool {
        let marks: Vec[ParseMark] = self.state_marks
        if mark_index < 0 || mark_index >= marks.len() {
            return false
        }
        let mark: ParseMark = parse_mark_at(marks, mark_index)
        self.state_pos = mark.mark_pos
        self.state_depth = mark.mark_depth
        self.state_overflow = mark.mark_overflow
        var errors: Vec[ParseError] = self.state_errors
        while errors.len() > mark.mark_errors {
            let popped: Option[ParseError] = errors.pop()
        }
        self.state_errors = errors
        return true
    }

    // ---- arena writes -----------------------------------------------------

    fn make_node(&self, kind: AstNodeKind, start: Int, end: Int) -> Int {
        return ast_arena_node_new(self.state_arena, ast_kind_index(kind), start, end)
    }

    fn node_push_child(&self, parent: Int, label: String, child: Int) -> Int {
        return ast_arena_node_push_child(self.state_arena, parent, label, child)
    }

    fn node_set_name(&self, id: Int, name: String) -> Bool {
        return ast_arena_node_set_name(self.state_arena, id, name)
    }

    fn node_set_text(&self, id: Int, text: String) -> Bool {
        return ast_arena_node_set_text(self.state_arena, id, text)
    }

    fn node_set_span(&self, id: Int, start: Int, end: Int) -> Bool {
        return ast_arena_node_set_span(self.state_arena, id, start, end)
    }

    /// The second span a node owns: a declaration name span (or alias span).
    fn node_set_aux_span(&self, id: Int, start: Int, end: Int) -> Bool {
        return ast_arena_node_set_aux_span(self.state_arena, id, start, end)
    }

    /// The kind-scoped numeric payload (extern function count, ...).
    fn node_set_detail(&self, id: Int, detail: Int) -> Bool {
        return ast_arena_node_set_detail(self.state_arena, id, detail)
    }

    fn node_add_flag(&self, id: Int, flag: Int) -> Bool {
        return ast_arena_node_add_flag(self.state_arena, id, flag)
    }

    fn index_label(&self, prefix: String, index: Int) -> String {
        var builder: Line = line_new()
        let wrote_prefix: Int = builder.text(prefix)
        let wrote_index: Int = builder.number(index)
        return builder.finish()
    }

    /// A `PathSegment` node for the identifier token at `index`.
    fn make_segment(&self, index: Int) -> Int {
        let segment: Int = self.make_node(AstNodeKind.PathSegment, self.token_start_at(index), self.token_end_at(index))
        let text: String = self.token_text_at(index)
        let set: Bool = self.node_set_text(segment, text)
        return segment
    }

    // ---- package / use ----------------------------------------------------

    fn parse_package_decl(var self) -> Int {
        if !self.expect(TokenKind.Package, PARSER_ERR_PACKAGE, "expected `package` declaration") {
            return 0 - 1
        }
        let start: Int = self.current_start()
        let path: Int = self.parse_path()
        if path < 0 {
            return 0 - 1
        }
        let end: Int = self.previous_end()
        let package_id: Int = self.make_node(AstNodeKind.Package, start, end)
        let pushed: Int = self.node_push_child(package_id, "path", path)
        return package_id
    }

    fn parse_use_decl(var self) -> Int {
        let start: Int = self.current_start()
        if !self.expect(TokenKind.Use, PARSER_ERR_USE, "expected `use` declaration") {
            return 0 - 1
        }
        let prefix: Int = self.parse_path()
        if prefix < 0 {
            return 0 - 1
        }
        let use_id: Int = self.make_node(AstNodeKind.Use, start, self.previous_end())
        let pushed_prefix: Int = self.node_push_child(use_id, "prefix", prefix)
        if self.at(TokenKind.Dot) {
            let consumed_dot: Token = self.bump()
            if !self.expect(TokenKind.LBrace, PARSER_ERR_USE, "expected `{` after `.` in grouped use") {
                return 0 - 1
            }
            var item_index: Int = 0
            while !self.at(TokenKind.RBrace) && !self.at_eof() {
                let name_start: Int = self.current_start()
                let name_index: Int = self.state_pos
                if !self.expect_ident_bare(PARSER_ERR_USE, "expected imported symbol name") {
                    return 0 - 1
                }
                let item_id: Int = self.make_node(AstNodeKind.UseItem, name_start, self.previous_end())
                let name_text: String = self.token_text_at(name_index)
                let set_name: Bool = self.node_set_name(item_id, name_text)
                if self.at(TokenKind.As) {
                    let consumed_as: Token = self.bump()
                    let alias_index: Int = self.state_pos
                    if !self.expect_ident_bare(PARSER_ERR_USE, "expected alias name after `as`") {
                        return 0 - 1
                    }
                    let alias_text: String = self.token_text_at(alias_index)
                    let set_alias: Bool = self.node_set_text(item_id, alias_text)
                    let alias_end: Int = self.previous_end()
                    let set_span: Bool = self.node_set_span(item_id, name_start, alias_end)
                }
                let label: String = self.index_label("group.", item_index)
                let pushed_item: Int = self.node_push_child(use_id, label, item_id)
                item_index = item_index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBrace, PARSER_ERR_USE, "expected `}` to close grouped use") {
                return 0 - 1
            }
        }
        if self.at(TokenKind.As) {
            let consumed_as: Token = self.bump()
            let alias_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_USE, "expected alias name after `as`") {
                return 0 - 1
            }
            let alias_text: String = self.token_text_at(alias_index)
            let set_alias: Bool = self.node_set_name(use_id, alias_text)
            let alias_end: Int = self.previous_end()
            let set_span: Bool = self.node_set_span(use_id, start, alias_end)
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi_end: Token = self.bump()
        }
        let set_end: Bool = self.node_set_span(use_id, start, self.previous_end())
        return use_id
    }

    fn parse_path(var self) -> Int {
        let start: Int = self.current_start()
        let first_index: Int = self.state_pos
        if !self.expect_path_ident(PARSER_ERR_PATH, "expected identifier path segment") {
            return 0 - 1
        }
        var segments: Vec[Int] = Vec.new(0)
        let first_segment: Int = self.make_segment(first_index)
        segments.push(first_segment)
        while self.at(TokenKind.Dot) && self.nth_kind(1) == TokenKind.Ident {
            let consumed_dot: Token = self.bump()
            let segment_index: Int = self.state_pos
            if !self.expect_path_ident(PARSER_ERR_PATH, "expected identifier after `.`") {
                return 0 - 1
            }
            let segment: Int = self.make_segment(segment_index)
            segments.push(segment)
        }
        let end: Int = self.previous_end()
        let path_id: Int = self.make_node(AstNodeKind.Path, start, end)
        var label_index: Int = 0
        while label_index < segments.len() {
            let segment: Int = vector_int_at(segments, label_index)
            let label: String = self.index_label("segment.", label_index)
            let pushed: Int = self.node_push_child(path_id, label, segment)
            label_index = label_index + 1
        }
        return path_id
    }

    // ---- P2a items: const / static / type / extern ------------------------

    /// Skip a type spelling by token balance.
    ///
    /// P3 owns the `ty` children, so P2a only has to find where a type ends:
    /// the `=` or `;` that follows it at depth zero. Bracketed and
    /// parenthesised groups stay balanced, so `[Int; 2]` and `(Int, Int)`
    /// never stop the scan early. Reports "expected type" when the type is
    /// empty (Rust `parse_type` behaviour).
    fn skip_type_tokens(var self, code: Int) -> Bool {
        var depth: Int = 0
        var consumed: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 && (kind == TokenKind.Eq || kind == TokenKind.Semi || kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket) {
                done = true
            } else if depth == 0 && consumed > 0 && self.at_item_start() {
                // Interface mode has no trailing `;`: a new item keyword ends
                // the type. A type that *starts* with `fn` is still consumed.
                done = true
            } else if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                let consumed_open: Token = self.bump()
                depth = depth + 1
                consumed = consumed + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                let consumed_close: Token = self.bump()
                depth = depth - 1
                consumed = consumed + 1
            } else {
                let consumed_token: Token = self.bump()
                consumed = consumed + 1
            }
        }
        if consumed == 0 {
            self.fail_expected(code, "expected type")
            return false
        }
        return true
    }

    /// Skip an initializer expression by token balance.
    ///
    /// P5 owns `value` expressions, so P2a stops at the `;` that ends the
    /// declaration (or at the next item keyword after a recovered miss).
    /// Groups keep their own semicolons (`{ a; b }`) out of the scan.
    fn skip_expr_tokens(var self, code: Int) -> Bool {
        var depth: Int = 0
        var consumed: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 && kind == TokenKind.Semi {
                done = true
            } else if depth == 0 && consumed > 0 && self.at_item_start() {
                done = true
            } else if depth == 0 && (kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket) {
                done = true
            } else if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                let consumed_open: Token = self.bump()
                depth = depth + 1
                consumed = consumed + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                let consumed_close: Token = self.bump()
                depth = depth - 1
                consumed = consumed + 1
            } else {
                let consumed_token: Token = self.bump()
                consumed = consumed + 1
            }
        }
        if consumed == 0 {
            self.fail_expected(code, "expected value after `=`")
            return false
        }
        return true
    }

    /// Skip the rest of an item P2a does not model yet (an `extern "abi" fn`
    /// without a block), by token balance, stopping at a depth-zero `;`, the
    /// next item keyword, or the closing delimiter of an enclosing construct.
    /// Never reports: the caller decides diagnostics.
    fn skip_item_tail(var self) -> Void {
        var depth: Int = 0
        var consumed: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 && kind == TokenKind.Semi {
                done = true
            } else if depth == 0 && consumed > 0 && self.at_item_start() {
                done = true
            } else if depth == 0 && (kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket) {
                done = true
            } else if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                let consumed_open: Token = self.bump()
                depth = depth + 1
                consumed = consumed + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                let consumed_close: Token = self.bump()
                depth = depth - 1
                consumed = consumed + 1
            } else {
                let consumed_token: Token = self.bump()
                consumed = consumed + 1
            }
        }
        return
    }

    /// `const NAME: Type [= value];` and `static NAME: Type [= value];`
    ///
    /// Both are an `ItemKind::GlobalDecl` in the Rust front end, so both use
    /// this one shape: kind, item span (with the leading visibility), name,
    /// name span and the public flag. `ty` / `value` children are P3 work.
    fn parse_global_decl(var self, kind: AstNodeKind, item_start: Int, visibility: Int) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_GLOBAL, "expected global name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        if !self.expect(TokenKind.Colon, PARSER_ERR_GLOBAL, "expected `:` after global name") {
            return 0 - 1
        }
        if !self.skip_type_tokens(PARSER_ERR_GLOBAL) {
            return 0 - 1
        }
        if self.at(TokenKind.Eq) {
            let consumed_eq: Token = self.bump()
            if !self.skip_expr_tokens(PARSER_ERR_GLOBAL) {
                return 0 - 1
            }
        } else if !self.state_interface {
            self.fail_expected(PARSER_ERR_GLOBAL, "expected `=` after global type")
            return 0 - 1
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi: Token = self.bump()
        }
        let end: Int = self.previous_end()
        let global_id: Int = self.make_node(kind, item_start, end)
        let set_name: Bool = self.node_set_name(global_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(global_id, name_start, name_end)
        if visibility != 0 {
            let added: Bool = self.node_add_flag(global_id, ast_flag_public())
        }
        return global_id
    }

    /// `type NAME[G] = Type;` and `opaque type NAME[G] = Type;`
    ///
    /// Alias span is carried by the node aux slot (no alias node yet); the
    /// generic parameter list is validated for balance and skipped, `ty` is
    /// P3 work. `is_opaque` is the leading `opaque` keyword, not a character.
    fn parse_type_alias(var self, item_start: Int, visibility: Int, is_opaque: Bool) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_TYPE_ALIAS, "expected type alias name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        if !self.skip_generic_params() {
            return 0 - 1
        }
        if !self.expect(TokenKind.Eq, PARSER_ERR_TYPE_ALIAS, "expected `=` in type alias") {
            return 0 - 1
        }
        if !self.skip_type_tokens(PARSER_ERR_TYPE_ALIAS) {
            return 0 - 1
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi: Token = self.bump()
        }
        let end: Int = self.previous_end()
        let alias_id: Int = self.make_node(AstNodeKind.TypeAlias, item_start, end)
        let set_name: Bool = self.node_set_name(alias_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(alias_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(alias_id, ast_flag_public())
        }
        if is_opaque {
            let added_opaque: Bool = self.node_add_flag(alias_id, ast_flag_opaque())
        }
        return alias_id
    }

    /// `extern "abi" { [pub] [unsafe] fn ...; ... }`
    ///
    /// The block node carries the ABI text and the function count (`detail`).
    /// Child `Function` nodes are P2b/P3 work; their signatures are skipped
    /// for balance here. A bare `extern "abi" fn f();` is a `Function` item in
    /// the Rust front end, so P2a skips it without a node *and* without a
    /// diagnostic until P2b builds it.
    fn parse_extern_item(var self, item_start: Int, visibility: Int, is_async: Bool) -> Int {
        if is_async {
            self.push_error_here(PARSER_ERR_EXTERN, "`extern` items cannot be `async`")
            return 0 - 1
        }
        let abi_index: Int = self.state_pos
        if !self.at(TokenKind.String) {
            self.fail_expected(PARSER_ERR_EXTERN, "expected ABI string after `extern`")
            return 0 - 1
        }
        let consumed_abi: Token = self.bump()
        let abi_text: String = self.token_text_at(abi_index)
        if !self.at(TokenKind.LBrace) {
            self.skip_item_tail()
            if self.at(TokenKind.Semi) {
                let consumed_semi: Token = self.bump()
            }
            return 0 - 1
        }
        let consumed_open: Token = self.bump()
        var functions: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            if self.at(TokenKind.Pub) {
                let consumed_pub: Token = self.bump()
            }
            if self.at(TokenKind.LegacyAsync) {
                let error_start: Int = self.current_start()
                let error_end: Int = self.current_end()
                let consumed_async: Token = self.bump()
                self.push_error_span(error_start, error_end, PARSER_ERR_ASYNC, "`async fn` was removed from the language: write `fn` and start work with `go f(args)`")
            }
            if self.at(TokenKind.Unsafe) {
                let consumed_unsafe: Token = self.bump()
            }
            if !self.at(TokenKind.Fn) {
                self.fail_expected(PARSER_ERR_EXTERN, "expected `fn` in extern block")
                return 0 - 1
            }
            let consumed_fn: Token = self.bump()
            self.skip_extern_signature()
            functions = functions + 1
        }
        if !self.expect(TokenKind.RBrace, PARSER_ERR_EXTERN, "expected `}` after extern block") {
            return 0 - 1
        }
        let end: Int = self.previous_end()
        let block_id: Int = self.make_node(AstNodeKind.ExternBlock, item_start, end)
        let set_text: Bool = self.node_set_text(block_id, abi_text)
        let set_detail: Bool = self.node_set_detail(block_id, functions)
        if visibility != 0 {
            let added: Bool = self.node_add_flag(block_id, ast_flag_public())
        }
        return block_id
    }

    /// Skip one extern function signature up to and including its `;` if present.
    ///
    /// `crates/ql-parser/src/parser/item.rs` ends each extern member with
    /// `parse_function_decl(..., FunctionBodyMode::Forbidden)` and then a
    /// lenient `eat(Semi)`, so a missing `;` before the block's `}` is not a
    /// diagnostic there; the tokens stay balanced here either way and P2b
    /// takes over the real signature.
    fn skip_extern_signature(var self) -> Void {
        var depth: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 && (kind == TokenKind.Semi || kind == TokenKind.RBrace) {
                done = true
            } else if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                let consumed_open: Token = self.bump()
                depth = depth + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                let consumed_close: Token = self.bump()
                if depth > 0 {
                    depth = depth - 1
                }
            } else {
                let consumed_token: Token = self.bump()
            }
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi: Token = self.bump()
        }
        return
    }

    // ---- items ------------------------------------------------------------

    /// Skip an item P2a cannot represent yet, by token balance, and return
    /// "no node" (struct, data struct, enum, trait, impl, extend).
    fn skip_unknown_item(var self) -> Int {
        let consumed_keyword: Token = self.bump()
        var depth: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            if depth == 0 && self.at_item_start() {
                done = true
            } else {
                let kind: TokenKind = self.peek_kind()
                if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                    let consumed_open: Token = self.bump()
                    depth = depth + 1
                } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                    let consumed_close: Token = self.bump()
                    if depth > 0 {
                        depth = depth - 1
                    }
                } else if depth == 0 && kind == TokenKind.Semi {
                    let consumed_semi: Token = self.bump()
                    done = true
                } else {
                    let consumed: Token = self.bump()
                }
            }
        }
        return 0 - 1
    }

    fn parse_item(var self) -> Int {
        let start: Int = self.current_start()
        var visibility: Int = 0
        if self.eat(TokenKind.Pub) {
            visibility = 1
        }
        var is_async: Bool = false
        var is_unsafe: Bool = false
        var modifying: Bool = true
        while modifying {
            if self.at(TokenKind.LegacyAsync) {
                let error_start: Int = self.current_start()
                let error_end: Int = self.current_end()
                let consumed: Token = self.bump()
                self.push_error_span(error_start, error_end, PARSER_ERR_ASYNC, "`async fn` was removed from the language: write `fn` and start work with `go f(args)`")
                is_async = true
            } else if self.at(TokenKind.Unsafe) && !is_unsafe {
                let consumed: Token = self.bump()
                is_unsafe = true
            } else {
                modifying = false
            }
        }
        if self.at(TokenKind.Fn) {
            let consumed_fn: Token = self.bump()
            return self.parse_function_decl(start, visibility, is_async, is_unsafe)
        }
        if self.at(TokenKind.Const) {
            let consumed_const: Token = self.bump()
            return self.parse_global_decl(AstNodeKind.Const, start, visibility)
        }
        if self.at(TokenKind.Static) {
            let consumed_static: Token = self.bump()
            return self.parse_global_decl(AstNodeKind.Static, start, visibility)
        }
        if self.at(TokenKind.Type) {
            let consumed_type: Token = self.bump()
            return self.parse_type_alias(start, visibility, false)
        }
        if self.at(TokenKind.Opaque) {
            let consumed_opaque: Token = self.bump()
            if !self.expect(TokenKind.Type, PARSER_ERR_TYPE_ALIAS, "expected `type` after `opaque`") {
                return 0 - 1
            }
            return self.parse_type_alias(start, visibility, true)
        }
        if self.at(TokenKind.Extern) {
            // `extern struct` / `extern data struct` / `extern enum` are P2b.
            if self.nth_kind(1) == TokenKind.Struct || self.nth_kind(1) == TokenKind.Data || self.nth_kind(1) == TokenKind.Enum {
                return self.skip_unknown_item()
            }
            let consumed_extern: Token = self.bump()
            return self.parse_extern_item(start, visibility, is_async)
        }
        if self.at(TokenKind.Struct) || self.at(TokenKind.Data) || self.at(TokenKind.Enum) || self.at(TokenKind.Trait) || self.at(TokenKind.Impl) || self.at(TokenKind.Extend) {
            return self.skip_unknown_item()
        }
        if is_async || is_unsafe {
            self.push_error_here(PARSER_ERR_ITEM_MODIFIER, "expected `fn` after item modifier")
            return 0 - 1
        }
        self.push_error_here(PARSER_ERR_ITEM, "expected item declaration")
        return 0 - 1
    }

    fn parse_function_decl(var self, item_start: Int, visibility: Int, is_async: Bool, is_unsafe: Bool) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_FUNCTION_NAME, "expected function name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        if !self.skip_generic_params() {
            return 0 - 1
        }
        if self.at(TokenKind.LParen) {
            if !self.skip_group() {
                self.fail_expected(PARSER_ERR_PARAMS, "expected `)` after parameter list")
                return 0 - 1
            }
        } else {
            self.fail_expected(PARSER_ERR_PARAMS, "expected `(` after function name")
            return 0 - 1
        }
        if self.at(TokenKind.Arrow) {
            let consumed_arrow: Token = self.bump()
            if !self.skip_return_type() {
                return 0 - 1
            }
        }
        if !self.skip_where_clause() {
            return 0 - 1
        }
        var body: Int = 0 - 1
        if self.at(TokenKind.LBrace) {
            if self.state_interface {
                let closed_interface: Bool = self.skip_block_tokens(0)
                if !closed_interface {
                    return 0 - 1
                }
            } else {
                body = self.parse_function_body()
                if body < 0 {
                    return 0 - 1
                }
            }
        } else if !self.state_interface {
            self.fail_expected(PARSER_ERR_BODY, "expected `{` to start block")
            return 0 - 1
        } else if self.at(TokenKind.Semi) {
            let consumed_semi_body: Token = self.bump()
        }
        let end: Int = self.previous_end()
        let function_id: Int = self.make_node(AstNodeKind.Function, item_start, end)
        let set_name: Bool = self.node_set_name(function_id, name_text)
        if visibility != 0 {
            let added: Bool = self.node_add_flag(function_id, ast_flag_public())
        }
        if is_async {
            let added: Bool = self.node_add_flag(function_id, ast_flag_async())
        }
        if is_unsafe {
            let added: Bool = self.node_add_flag(function_id, ast_flag_unsafe())
        }
        if body >= 0 {
            let pushed: Int = self.node_push_child(function_id, "body", body)
        }
        return function_id
    }

    fn parse_function_body(var self) -> Int {
        let start: Int = self.current_start()
        let closed: Bool = self.skip_block_tokens(0)
        if !closed {
            return 0 - 1
        }
        let end: Int = self.previous_end()
        return self.make_node(AstNodeKind.Block, start, end)
    }

    fn skip_generic_params(var self) -> Bool {
        if !self.at(TokenKind.LBracket) {
            return true
        }
        if !self.skip_group() {
            self.fail_expected(PARSER_ERR_GENERICS, "expected `]` after generic parameter list")
            return false
        }
        return true
    }

    fn skip_return_type(var self) -> Bool {
        var consumed: Int = 0
        while !self.at(TokenKind.Where) && !self.at(TokenKind.LBrace) && !self.at(TokenKind.Semi) && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if kind == TokenKind.LParen || kind == TokenKind.LBracket {
                if !self.skip_group() {
                    self.fail_expected(PARSER_ERR_RETURN_TYPE, "expected `)` after return type")
                    return false
                }
            } else {
                let skipped: Token = self.bump()
            }
            consumed = consumed + 1
        }
        if consumed == 0 {
            self.fail_expected(PARSER_ERR_RETURN_TYPE, "expected return type after `->`")
            return false
        }
        return true
    }

    fn skip_where_clause(var self) -> Bool {
        if !self.at(TokenKind.Where) {
            return true
        }
        let consumed_where: Token = self.bump()
        var consumed: Int = 0
        while !self.at(TokenKind.LBrace) && !self.at(TokenKind.Semi) && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if kind == TokenKind.LParen || kind == TokenKind.LBracket {
                if !self.skip_group() {
                    self.fail_expected(PARSER_ERR_WHERE, "expected `}` to close where clause")
                    return false
                }
            } else {
                let skipped: Token = self.bump()
            }
            consumed = consumed + 1
        }
        return true
    }

    // ---- driver -----------------------------------------------------------

    fn lex_input(var self) -> Int {
        let view: StringView = view(self.state_source)
        var lex: LexOutput = self.state_lex
        let count: Int = lex.lex_all(view)
        self.state_lex = lex
        return count
    }

    /// Lex and parse the whole module; returns the number of items in the arena.
    fn run_module(var self) -> Int {
        if self.state_started {
            return self.state_items.len()
        }
        self.state_started = true
        let count: Int = self.lex_input()
        if self.lex_error_count() > 0 {
            self.state_lex_failed = true
            return 0
        }
        if self.at(TokenKind.Package) {
            let package_id: Int = self.parse_package_decl()
            if package_id < 0 {
                self.state_aborted = true
                return 0
            }
            self.state_package = package_id
        }
        while self.at(TokenKind.Use) {
            let use_id: Int = self.parse_use_decl()
            if use_id < 0 {
                self.state_aborted = true
                return self.state_items.len()
            }
            var uses: Vec[Int] = self.state_uses
            uses.push(use_id)
            self.state_uses = uses
        }
        var guard: Int = 0
        while !self.at_eof() && guard < PARSER_ITEM_GUARD {
            let before: Int = self.state_pos
            let item: Int = self.parse_item()
            if item >= 0 {
                var items: Vec[Int] = self.state_items
                items.push(item)
                self.state_items = items
            } else {
                self.synchronize_item()
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
                self.state_guard_hits = self.state_guard_hits + 1
            }
            guard = guard + 1
        }
        if guard >= PARSER_ITEM_GUARD {
            self.state_budget_exhausted = true
            self.push_error_here(PARSER_ERR_BUDGET, "parser recovery limit reached (4096 items); giving up")
        }
        return self.state_items.len()
    }

    // ---- accessors used by the package-root wrappers ----------------------

    fn done(&self) -> Bool {
        if self.state_lex_failed {
            return true
        }
        return self.state_aborted
    }

    fn ok(&self) -> Bool {
        if self.state_lex_failed || self.state_aborted {
            return false
        }
        return self.state_errors.len() == 0
    }

    fn error_count(&self) -> Int {
        return self.state_errors.len()
    }

    fn error_code_text(&self, index: Int) -> String {
        let errors: Vec[ParseError] = self.state_errors
        if index < 0 || index >= errors.len() {
            return empty_string()
        }
        let error: ParseError = parse_error_at(errors, index)
        var builder: Line = line_new()
        let wrote_prefix: Int = builder.text("E-PARSE-")
        let wrote_number: Int = builder.number(error.error_code + 1)
        return builder.finish()
    }

    fn error_message_text(&self, index: Int) -> String {
        let errors: Vec[ParseError] = self.state_errors
        if index < 0 || index >= errors.len() {
            return empty_string()
        }
        let error: ParseError = parse_error_at(errors, index)
        let pool: Vec[String] = self.state_message_pool
        let slot: *mut String = pool.get(error.error_message)
        let empty_slot: *mut String = none
        if slot == empty_slot {
            return empty_string()
        }
        let message: String = unsafe {
            *slot
        }
        return view(message).copy()
    }

    fn use_count(&self) -> Int {
        return self.state_uses.len()
    }

    fn item_count(&self) -> Int {
        return self.state_items.len()
    }

    fn lex_error_count(&self) -> Int {
        let lex: LexOutput = self.state_lex
        return lex.error_count()
    }
}

// ---- package-root handle surface -----------------------------------------

/// Parse `source` and return the arena: the root-level entry point.
pub fn parser_compile(source: String, interface_mode: Bool) -> *mut U8 {
    let state: *mut U8 = parser_new(source, interface_mode)
    let empty: *mut U8 = none
    if state == empty {
        return empty
    }
    let parsed: Int = parser_run(state)
    return state
}

/// Run the parser over the state created by `parser_new`.
pub fn parser_run(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    var state: ParseState = state_read(handle)
    let result: Int = state.run_module()
    state_write(handle, state)
    return result
}

pub fn parser_ok(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let state: ParseState = state_read(handle)
    return state.ok()
}

pub fn parser_lex_failed(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return true
    }
    let state: ParseState = state_read(handle)
    return state.state_lex_failed
}

pub fn parser_aborted(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return true
    }
    let state: ParseState = state_read(handle)
    return state.state_aborted
}

pub fn parser_overflowed(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let state: ParseState = state_read(handle)
    return state.state_overflow
}

pub fn parser_budget_exhausted(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let state: ParseState = state_read(handle)
    return state.state_budget_exhausted
}

pub fn parser_error_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.error_count()
}

pub fn parser_error_start(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.error_count() {
        return 0
    }
    let errors: Vec[ParseError] = state.state_errors
    let error: ParseError = parse_error_at(errors, index)
    return error.error_start
}

pub fn parser_error_end(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.error_count() {
        return 0
    }
    let errors: Vec[ParseError] = state.state_errors
    let error: ParseError = parse_error_at(errors, index)
    return error.error_end
}

pub fn parser_error_kind(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.error_count() {
        return 0
    }
    let errors: Vec[ParseError] = state.state_errors
    let error: ParseError = parse_error_at(errors, index)
    return error.error_code
}

pub fn parser_error_code(handle: *mut U8, index: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return empty_string()
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.error_count() {
        return empty_string()
    }
    return state.error_code_text(index)
}

pub fn parser_error_message(handle: *mut U8, index: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return empty_string()
    }
    let state: ParseState = state_read(handle)
    return state.error_message_text(index)
}

pub fn parser_error_cap() -> Int {
    return PARSER_ERROR_CAP
}

pub fn parser_max_nesting() -> Int {
    return PARSER_MAX_NESTING_DEPTH
}

pub fn parser_guard_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.state_guard_hits
}

pub fn parser_max_depth(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.state_max_depth
}

pub fn parser_pos(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.state_pos
}

pub fn parser_at_eof(handle: *mut U8) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return true
    }
    let state: ParseState = state_read(handle)
    return state.at_eof()
}

pub fn parser_arena(handle: *mut U8) -> *mut U8 {
    let empty: *mut U8 = none
    if handle == empty {
        return empty
    }
    let state: ParseState = state_read(handle)
    return state.state_arena
}

pub fn parser_package(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let state: ParseState = state_read(handle)
    return state.state_package
}

pub fn parser_use_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.use_count()
}

pub fn parser_use_at(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.use_count() {
        return 0 - 1
    }
    let uses: Vec[Int] = state.state_uses
    return vector_int_at(uses, index)
}

pub fn parser_item_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.item_count()
}

pub fn parser_item_at(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let state: ParseState = state_read(handle)
    if index < 0 || index >= state.item_count() {
        return 0 - 1
    }
    let items: Vec[Int] = state.state_items
    return vector_int_at(items, index)
}

pub fn parser_mark(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var state: ParseState = state_read(handle)
    let index: Int = state.push_mark()
    state_write(handle, state)
    return index
}

pub fn parser_reset(handle: *mut U8, mark_index: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var state: ParseState = state_read(handle)
    let reset: Bool = state.reset_to_mark(mark_index)
    state_write(handle, state)
    return reset
}

pub fn parser_lex_error_count(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    return state.lex_error_count()
}

pub fn parser_lex_error_start(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    let lex: LexOutput = state.state_lex
    if index < 0 || index >= lex.error_count() {
        return 0
    }
    return lex.error_start(index)
}

pub fn parser_lex_error_end(handle: *mut U8, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let state: ParseState = state_read(handle)
    let lex: LexOutput = state.state_lex
    if index < 0 || index >= lex.error_count() {
        return 0
    }
    return lex.error_end(index)
}

pub fn parser_lex_error_message(handle: *mut U8, index: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return empty_string()
    }
    let state: ParseState = state_read(handle)
    let lex: LexOutput = state.state_lex
    if index < 0 || index >= lex.error_count() {
        return empty_string()
    }
    return lex.error_message(index)
}
