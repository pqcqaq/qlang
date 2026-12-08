// P3 slice: the type, path, generic parameter and parameter-list parser.
//
// This module owns the syntax the P2 item parsers currently only scan over:
//
//   * type expressions - `*const T` / `*mut T` / `*T` pointers, `[T; N]`
//     arrays, `(T)`, `(T,)`, `()`, `(T, U)` tuples, `(T) -> U` callables and
//     named types (`Int`, `Vec[U8, Len]`, `std.string.String`). The spelling
//     and the arena shape follow `crates/ql-parser/src/parser/item.rs`
//     (`parse_type_inner`) and the A0 dump (`crates/ql-ast/src/dump.rs`):
//     `TypePointer{inner}`, `TypeArray{element}` + length text, `TypeNamed`
//     `{path, arg.N}`, `TypeTuple{item.N}`, `TypeCallable{param.N, ret}`;
//   * paths - `a::b` does not exist in this baseline: the reference path
//     syntax is `a.b` (crates/ql-parser/src/parser/mod.rs `parse_path`), with
//     one `PathSegment` child per identifier;
//   * generic parameters (`[T: Bound + Other]`), bounds and `where` clauses;
//   * parameter lists: the five receiver forms (`self`, `var self`,
//     `move self`, `&self`, `&mut self`) and regular `name: Ty` parameters
//     (the default expression after `=` is P5, this slice leaves it alone).
//
// Error behaviour copies the reference parser byte for byte where it is
// observable: `expect` reports `<base>, found <token>` at the current token,
// `expect_ident_token` reports the bare `<base>` (with the reserved `data`
// special case), the receiver branch reports its own four wordings, arrays
// validate the length literal with the reference `parse_usize_literal` range,
// and recursion through `parse_type` is capped at 64 with the reference
// "is nested too deeply (limit 64); simplify the input" diagnostic.
//
// The state lives behind a `*mut U8` handle exactly like `parser.ql`; the arena
// is passed in from the caller and stays owned by it (this module never
// allocates or releases an arena). Diagnostics are stored as spans + code +
// interned message text in the same shape as `parser.ql`'s `ParseError`, so
// the wiring slice can move them into the main parser's error list unchanged.
//
// Everything public is a free function taking the handle, like the `parse_*`
// surface of the package root, so the wiring slice only has to thread the
// handle. The `parse_*_into(parent, label)` variants append the node to an
// existing parent and are what `parser.ql` should call for `ty` / `ret` /
// `target` / `param.N` children.

package selfhost.frontend.parser_type

use selfhost.frontend.ast.AstNodeKind as AstNodeKind
use selfhost.frontend.ast.{arena_node_add_flag as ast_arena_node_add_flag, arena_node_new as ast_arena_node_new, arena_node_push_child as ast_arena_node_push_child, arena_node_set_aux_span as ast_arena_node_set_aux_span, arena_node_set_detail as ast_arena_node_set_detail, arena_node_set_name as ast_arena_node_set_name, arena_node_set_span as ast_arena_node_set_span, arena_node_set_text as ast_arena_node_set_text, arena_node_span_end as ast_arena_node_span_end, arena_node_span_start as ast_arena_node_span_start, flag_borrow as ast_flag_borrow, flag_pointer_const as ast_flag_pointer_const, level_kind_index as ast_kind_index}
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
use std.string.String.{view}
use std.string.StringView as StringView
use std.string.StringView.{byte_at, copy, len, order, slice}

// ---- bounds ---------------------------------------------------------------

/// Maximum number of stored diagnostics; one more is only a flag.
const TYPE_ERROR_CAP: Int = 32
/// Recursion cap shared with the main parser (`PARSER_MAX_NESTING_DEPTH`).
const TYPE_MAX_NESTING_DEPTH: Int = 64

// ---- diagnostic codes -----------------------------------------------------

const TYPE_ERR_PATH: Int = 1
const TYPE_ERR_TYPE: Int = 2
const TYPE_ERR_PARAM: Int = 3
const TYPE_ERR_GENERIC: Int = 4
const TYPE_ERR_WHERE: Int = 5
const TYPE_ERR_NESTING: Int = 6
const TYPE_ERR_LENGTH: Int = 7

// ---- receiver detail codes (AstNodeKind.ParamReceiver) --------------------

const RECEIVER_READONLY: Int = 1
const RECEIVER_MUTABLE: Int = 2
const RECEIVER_MOVE: Int = 3
const RECEIVER_EXCLUSIVE: Int = 4
const RECEIVER_SHARED: Int = 5

// ---- state ----------------------------------------------------------------

/// One diagnostic: span, a slice-local code and an interned message id.
pub struct TypeError {
    error_start: Int,
    error_end: Int,
    error_code: Int,
    error_message: Int,
}

/// The whole type-parser state; owned by `*mut U8` (see `type_parser_new`).
pub struct TypeState {
    state_source: String,
    state_lex: LexOutput,
    state_arena: *mut U8,
    state_pos: Int,
    state_depth: Int,
    state_max_depth: Int,
    state_lex_failed: Bool,
    state_errors: Vec[TypeError],
    state_message_pool: Vec[String],
}

// ---- handle helpers -------------------------------------------------------

fn type_state_read(handle: *mut U8) -> TypeState {
    let typed: *mut TypeState = unsafe {
        handle as *mut TypeState
    }
    let value: TypeState = unsafe {
        *typed
    }
    return value
}

fn type_state_write(handle: *mut U8, value: TypeState) -> Void {
    let typed: *mut TypeState = unsafe {
        handle as *mut TypeState
    }
    unsafe {
        *typed = value;
    }
    return
}

fn type_error_at(values: Vec[TypeError], index: Int) -> TypeError {
    let slot: *mut TypeError = values.get(index)
    let empty: *mut TypeError = none
    if slot == empty {
        return TypeError { error_start: 0, error_end: 0, error_code: 0, error_message: 0 }
    }
    return unsafe {
        *slot
    }
}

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

fn empty_string() -> String {
    var builder: Line = line_new()
    return builder.finish()
}

// ---- literal helpers ------------------------------------------------------

fn byte_at_or(text: StringView, index: Int) -> Int {
    return match text.byte_at(index) {
        Option.Some(inner) => inner,
        Option.None => 0 - 1,
    }
}

/// The reference `ql_ast::parse_usize_literal`, reduced to a range check.
///
/// It accepts the literal after the optional `0x` / `0b` / `0o` prefix with
/// `_` separators, and it must fit in `usize` (64-bit here). The exact value is
/// never needed, so this compares significant digits against `u64::MAX`
/// instead of computing a number. Consumes `raw`.
fn literal_fits_usize(raw: String) -> Bool {
    var builder: Line = line_new()
    var index: Int = 0
    let chars: StringView = view(raw)
    let raw_len: Int = chars.len()
    while index < raw_len {
        let byte: Int = byte_at_or(chars, index)
        if byte != 95 {
            let piece: StringView = chars.slice(index, 1)
            let copied: String = piece.copy()
            let wrote: Int = builder.text(copied)
            let freed: Int = free_string(copied)
        }
        index = index + 1
    }
    let text: String = builder.finish()
    let freed_raw: Int = free_string(raw)
    let digits: StringView = view(text)
    let text_len: Int = digits.len()
    var base: Int = 10
    var offset: Int = 0
    if text_len >= 2 {
        let first: Int = byte_at_or(digits, 0)
        if first == 48 {
            let second: Int = byte_at_or(digits, 1)
            if second == 120 || second == 88 {
                base = 16
                offset = 2
            } else if second == 98 || second == 66 {
                base = 2
                offset = 2
            } else if second == 111 || second == 79 {
                base = 8
                offset = 2
            }
        }
    }
    var significant: Int = offset
    while significant + 1 < text_len && byte_at_or(digits, significant) == 48 {
        significant = significant + 1
    }
    let significant_len: Int = text_len - significant
    var fits: Bool = false
    if significant_len > 0 {
        if base == 16 {
            fits = significant_len <= 16
        } else if base == 2 {
            fits = significant_len <= 64
        } else if base == 8 {
            if significant_len < 22 {
                fits = true
            } else if significant_len == 22 {
                let limit: StringView = view("1777777777777777777777")
                let tail: StringView = digits.slice(significant, significant_len)
                fits = tail.order(limit) <= 0
            }
        } else {
            if significant_len < 20 {
                fits = true
            } else if significant_len == 20 {
                let limit: StringView = view("18446744073709551615")
                let tail: StringView = digits.slice(significant, significant_len)
                fits = tail.order(limit) <= 0
            }
        }
    }
    let freed_text: Int = free_string(text)
    return fits
}

// ---- construction / teardown ---------------------------------------------

/// Allocate a type parser over a private copy of `source`, writing into the
/// caller-owned arena `arena`. The caller still owns `source` and `arena`.
pub fn type_parser_new(source: String, arena: *mut U8) -> *mut U8 {
    let raw: *mut U8 = alloc_bytes(sizeof(TypeState))
    let empty: *mut U8 = none
    if raw == empty {
        return empty
    }
    let owned_source: String = view(source).copy()
    var lex: LexOutput = lex_new()
    let token_count: Int = lex.lex_all(view(owned_source))
    var lex_failed: Bool = false
    if token_count <= 0 {
        lex_failed = true
    } else if lex.error_count() > 0 {
        lex_failed = true
    }
    let state: TypeState = TypeState { state_source: owned_source, state_lex: lex, state_arena: arena, state_pos: 0, state_depth: 0, state_max_depth: 0, state_lex_failed: lex_failed, state_errors: Vec.new(0), state_message_pool: Vec.new(0) }
    type_state_write(raw, state)
    return raw
}

/// Release the type parser, its token stream and every owned string.
///
/// The arena passed to `type_parser_new` is **not** released here: the caller
/// owns it (in the wiring slice it is the main parser's arena).
pub fn type_parser_free(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let state: TypeState = type_state_read(handle)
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
    let errors: Vec[TypeError] = state.state_errors
    errors.free()
    let owned_source: String = state.state_source
    let freed_source: Int = free_string(owned_source)
    let released: Int = release_bytes(handle)
    return released
}

// ---- the parser -----------------------------------------------------------

impl TypeState {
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
        let source_view: StringView = view(source)
        let lex: LexOutput = self.state_lex
        return lex.token_text(source_view, index)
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

    fn push_error_span(var self, start: Int, end: Int, code: Int, message: String) -> Void {
        if self.state_errors.len() >= TYPE_ERROR_CAP {
            let dropped: Int = free_string(message)
            return
        }
        var pool: Vec[String] = self.state_message_pool
        let interned: String = view(message).copy()
        let message_id: Int = pool.len()
        pool.push(interned)
        self.state_message_pool = pool
        var errors: Vec[TypeError] = self.state_errors
        errors.push(TypeError { error_start: start, error_end: end, error_code: code, error_message: message_id })
        self.state_errors = errors
        let freed: Int = free_string(message)
        return
    }

    fn push_error_here(var self, code: Int, message: String) -> Void {
        let start: Int = self.current_start()
        let end: Int = self.current_end()
        self.push_error_span(start, end, code, message)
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
        if view(text).len() == 0 {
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

    // ---- words ------------------------------------------------------------

    /// True when the token at `index` is the identifier word `word`.
    fn word_at(&self, index: Int, word: String) -> Bool {
        var matched: Bool = false
        if self.token_at_index(index).kind() == TokenKind.Ident {
            let text: String = self.token_text_at(index)
            matched = text == word
            let freed_text: Int = free_string(text)
        }
        let freed_word: Int = free_string(word)
        return matched
    }

    fn eat_mut_word(var self) -> Bool {
        if self.word_at(self.state_pos, "mut") {
            let consumed: Token = self.bump()
            return true
        }
        return false
    }

    /// True when the cursor token alone starts a receiver form.
    ///
    /// The reference only enters the receiver branch when the whole form is
    /// ahead; dispatching on the first token instead keeps every valid
    /// parameter a regular parameter while still reporting the reference
    /// wording for malformed receivers such as `(&mut)` and `(var)`.
    fn at_receiver_token(&self) -> Bool {
        if self.at(TokenKind.SelfKw) || self.at(TokenKind.Var) || self.at(TokenKind.MoveKw) || self.at(TokenKind.Amp) {
            return true
        }
        return false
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

    /// The reference `expect_ident_token`: bare wording (no `, found`) and the
    /// reserved `data` keyword special case, which consumes the token.
    fn expect_ident_token(var self, code: Int, base: String) -> Bool {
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

    // ---- nesting ----------------------------------------------------------

    fn enter_nesting(var self, construct: String) -> Bool {
        if self.state_depth >= TYPE_MAX_NESTING_DEPTH {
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
        self.push_error_here(TYPE_ERR_NESTING, message)
        return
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

    fn node_set_aux_span(&self, id: Int, start: Int, end: Int) -> Bool {
        return ast_arena_node_set_aux_span(self.state_arena, id, start, end)
    }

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

    // ---- types ------------------------------------------------------------

    /// The reference `parse_type`: one nesting level around `parse_type_inner`.
    fn parse_type_node(var self) -> Int {
        if !self.enter_nesting("type") {
            return 0 - 1
        }
        let node: Int = self.parse_type_inner()
        self.exit_nesting()
        return node
    }

    fn parse_type_inner(var self) -> Int {
        if self.at(TokenKind.Amp) {
            // `&T` is only meaningful on a regular parameter, where
            // `parse_param_node` consumes it. Anywhere else a borrow type
            // would name a reference value the language cannot store, pass
            // back or return, so report it and keep the underlying type for
            // recovery (mirrors the reference `parse_type_inner`).
            let borrow_start: Int = self.current_start()
            let borrow_end: Int = self.current_end()
            let consumed_amp: Token = self.bump()
            let is_mut: Bool = self.eat_mut_word()
            if is_mut {
                self.push_error_span(borrow_start, borrow_end, TYPE_ERR_TYPE, "mutable borrow types `&mut T` are not supported yet; use `&T` for a read-only borrow")
            } else {
                self.push_error_span(borrow_start, borrow_end, TYPE_ERR_TYPE, "borrow types `&T` are only allowed on function parameters")
            }
            return self.parse_type_node()
        }
        if self.at(TokenKind.Star) {
            return self.parse_pointer_node()
        }
        if self.at(TokenKind.LBracket) {
            return self.parse_array_node()
        }
        if self.at(TokenKind.LParen) {
            return self.parse_paren_node()
        }
        return self.parse_named_node()
    }

    /// `*T` / `*const T` / `*mut T` (`mut` is a contextual word, not a keyword).
    fn parse_pointer_node(var self) -> Int {
        let start: Int = self.current_start()
        let consumed_star: Token = self.bump()
        var is_const: Bool = false
        if self.eat(TokenKind.Const) {
            is_const = true
        } else if self.at(TokenKind.Ident) && self.word_at(self.state_pos, "mut") {
            let consumed_mut: Token = self.bump()
        }
        let inner: Int = self.parse_type_node()
        if inner < 0 {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.TypePointer, start, self.previous_end())
        if is_const {
            let flagged: Bool = self.node_add_flag(node, ast_flag_pointer_const())
        }
        let pushed: Int = self.node_push_child(node, "inner", inner)
        return node
    }

    /// `[T; N]`: `N` is an `Int` literal or a generic length name (`Ident`).
    fn parse_array_node(var self) -> Int {
        let start: Int = self.current_start()
        let consumed_open: Token = self.bump()
        let element: Int = self.parse_type_node()
        if element < 0 {
            return 0 - 1
        }
        if !self.expect(TokenKind.Semi, TYPE_ERR_TYPE, "expected `;` after array element type") {
            return 0 - 1
        }
        if !self.at(TokenKind.Int) && !self.at(TokenKind.Ident) {
            self.push_error_here(TYPE_ERR_TYPE, "expected array length literal or generic length after `;`")
            return 0 - 1
        }
        let length_index: Int = self.state_pos
        let length_kind: TokenKind = self.peek_kind()
        let length_start: Int = self.current_start()
        let length_end: Int = self.current_end()
        let length_text: String = self.token_text_at(length_index)
        var fits: Bool = true
        if length_kind == TokenKind.Int {
            fits = literal_fits_usize(length_text)
        } else {
            let freed: Int = free_string(length_text)
        }
        if !fits {
            self.push_error_span(length_start, length_end, TYPE_ERR_LENGTH, "array length literal must fit in `usize`")
            return 0 - 1
        }
        let consumed_length: Token = self.bump()
        if !self.expect(TokenKind.RBracket, TYPE_ERR_TYPE, "expected `]` after array type") {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.TypeArray, start, self.previous_end())
        let length: String = self.token_text_at(length_index)
        let set_length: Bool = self.node_set_text(node, length)
        let set_aux: Bool = self.node_set_aux_span(node, self.token_start_at(length_index), self.token_end_at(length_index))
        let pushed: Int = self.node_push_child(node, "element", element)
        return node
    }

    /// `()`, `(T)`, `(T,)`, `(T, U)` and the `(..) -> R` callable form.
    fn parse_paren_node(var self) -> Int {
        let start: Int = self.current_start()
        let consumed_open: Token = self.bump()
        var items: Vec[Int] = Vec.new(0)
        var item_count: Int = 0
        var saw_comma: Bool = false
        while !self.at(TokenKind.RParen) && !self.at_eof() {
            let inner: Int = self.parse_type_node()
            if inner < 0 {
                return 0 - 1
            }
            items.push(inner)
            item_count = item_count + 1
            if self.eat(TokenKind.Comma) {
                saw_comma = true
            } else {
                break
            }
        }
        if !self.expect(TokenKind.RParen, TYPE_ERR_TYPE, "expected `)` after type list") {
            return 0 - 1
        }
        if self.eat(TokenKind.Arrow) {
            let ret: Int = self.parse_type_node()
            if ret < 0 {
                return 0 - 1
            }
            let callable: Int = self.make_node(AstNodeKind.TypeCallable, start, self.previous_end())
            var index: Int = 0
            while index < item_count {
                let param: Int = vector_int_at(items, index)
                let label: String = self.index_label("param.", index)
                let pushed_param: Int = self.node_push_child(callable, label, param)
                index = index + 1
            }
            let pushed_ret: Int = self.node_push_child(callable, "ret", ret)
            return callable
        }
        if item_count == 1 && !saw_comma {
            return vector_int_at(items, 0)
        }
        let tuple: Int = self.make_node(AstNodeKind.TypeTuple, start, self.previous_end())
        var tuple_index: Int = 0
        while tuple_index < item_count {
            let item: Int = vector_int_at(items, tuple_index)
            let label: String = self.index_label("item.", tuple_index)
            let pushed_item: Int = self.node_push_child(tuple, label, item)
            tuple_index = tuple_index + 1
        }
        return tuple
    }

    /// A named type: `Path` plus optional `[Arg, ...]` generic arguments.
    fn parse_named_node(var self) -> Int {
        let start: Int = self.current_start()
        let path: Int = self.parse_path_node()
        if path < 0 {
            return 0 - 1
        }
        var args: Vec[Int] = Vec.new(0)
        var arg_count: Int = 0
        if self.eat(TokenKind.LBracket) {
            while !self.at(TokenKind.RBracket) && !self.at_eof() {
                let arg: Int = self.parse_type_node()
                if arg < 0 {
                    return 0 - 1
                }
                args.push(arg)
                arg_count = arg_count + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBracket, TYPE_ERR_TYPE, "expected `]` after generic arguments") {
                return 0 - 1
            }
        }
        let node: Int = self.make_node(AstNodeKind.TypeNamed, start, self.previous_end())
        let pushed_path: Int = self.node_push_child(node, "path", path)
        var index: Int = 0
        while index < arg_count {
            let arg: Int = vector_int_at(args, index)
            let label: String = self.index_label("arg.", index)
            let pushed_arg: Int = self.node_push_child(node, label, arg)
            index = index + 1
        }
        return node
    }

    /// `parse_path`: dotted segments (`a.b.c`), as the reference parser has it.
    fn parse_path_node(var self) -> Int {
        let start: Int = self.current_start()
        let first_index: Int = self.state_pos
        if !self.expect_ident_token(TYPE_ERR_PATH, "expected identifier path segment") {
            return 0 - 1
        }
        var segments: Vec[Int] = Vec.new(0)
        let first_segment: Int = self.make_segment(first_index)
        segments.push(first_segment)
        var segment_count: Int = 1
        while self.at(TokenKind.Dot) && self.nth_kind(1) == TokenKind.Ident {
            let consumed_dot: Token = self.bump()
            let segment_index: Int = self.state_pos
            if !self.expect_ident_token(TYPE_ERR_PATH, "expected identifier after `.`") {
                return 0 - 1
            }
            let segment: Int = self.make_segment(segment_index)
            segments.push(segment)
            segment_count = segment_count + 1
        }
        let end: Int = self.previous_end()
        let path: Int = self.make_node(AstNodeKind.Path, start, end)
        var index: Int = 0
        while index < segment_count {
            let segment: Int = vector_int_at(segments, index)
            let label: String = self.index_label("segment.", index)
            let pushed: Int = self.node_push_child(path, label, segment)
            index = index + 1
        }
        return path
    }

    // ---- generics / bounds / where ---------------------------------------

    /// `parse_bound_list`: `Path` (`+ Path`)*, appended as `bound.N`.
    fn parse_bound_list_into(var self, parent: Int) -> Bool {
        var index: Int = 0
        let first: Int = self.parse_path_node()
        if first < 0 {
            return false
        }
        let first_label: String = self.index_label("bound.", index)
        let pushed_first: Int = self.node_push_child(parent, first_label, first)
        index = 1
        while self.eat(TokenKind.Plus) {
            let bound: Int = self.parse_path_node()
            if bound < 0 {
                return false
            }
            let label: String = self.index_label("bound.", index)
            let pushed: Int = self.node_push_child(parent, label, bound)
            index = index + 1
        }
        return true
    }

    /// `[T: Bound + Other, U]`, appended as `generic.N`; a missing `[` is fine.
    fn parse_generic_params_into(var self, parent: Int) -> Bool {
        if !self.eat(TokenKind.LBracket) {
            return true
        }
        var index: Int = 0
        while !self.at(TokenKind.RBracket) && !self.at_eof() {
            let name_start: Int = self.current_start()
            let name_index: Int = self.state_pos
            if !self.expect_ident_token(TYPE_ERR_GENERIC, "expected generic parameter name") {
                return false
            }
            let name_end: Int = self.previous_end()
            let param: Int = self.make_node(AstNodeKind.GenericParam, name_start, name_end)
            let name: String = self.token_text_at(name_index)
            let set_name: Bool = self.node_set_name(param, name)
            let set_aux: Bool = self.node_set_aux_span(param, name_start, name_end)
            if self.eat(TokenKind.Colon) {
                if !self.parse_bound_list_into(param) {
                    return false
                }
            }
            let label: String = self.index_label("generic.", index)
            let pushed: Int = self.node_push_child(parent, label, param)
            index = index + 1
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        if !self.expect(TokenKind.RBracket, TYPE_ERR_GENERIC, "expected `]` after generic parameters") {
            return false
        }
        return true
    }

    /// `where T: Bound, U: Other`, appended as `where.N`; a missing `where` is
    /// fine. Stops at `{`, `;`, `)` or the end of the token stream, like the
    /// reference parser does.
    fn parse_where_clause_into(var self, parent: Int) -> Bool {
        if !self.eat(TokenKind.Where) {
            return true
        }
        var index: Int = 0
        while !self.at(TokenKind.LBrace) && !self.at(TokenKind.Semi) && !self.at(TokenKind.RParen) && !self.at_eof() {
            let target: Int = self.parse_type_node()
            if target < 0 {
                return false
            }
            if !self.expect(TokenKind.Colon, TYPE_ERR_WHERE, "expected `:` in where predicate") {
                return false
            }
            let target_start: Int = self.node_span_start_of(target)
            let target_end: Int = self.node_span_end_of(target)
            let predicate: Int = self.make_node(AstNodeKind.WherePredicate, target_start, target_end)
            let pushed_target: Int = self.node_push_child(predicate, "target", target)
            if !self.parse_bound_list_into(predicate) {
                return false
            }
            let label: String = self.index_label("where.", index)
            let pushed: Int = self.node_push_child(parent, label, predicate)
            index = index + 1
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        return true
    }

    // ---- parameters -------------------------------------------------------

    /// One receiver parameter (`self` / `var self` / `move self` / `&self` /
    /// `&mut self`), with the reference wording for each malformed form.
    fn parse_receiver_node(var self) -> Int {
        let start: Int = self.current_start()
        var code: Int = RECEIVER_READONLY
        if self.eat(TokenKind.Var) {
            if !self.expect(TokenKind.SelfKw, TYPE_ERR_PARAM, "expected `self` after `var`") {
                return 0 - 1
            }
            code = RECEIVER_MUTABLE
        } else if self.eat(TokenKind.MoveKw) {
            if !self.expect(TokenKind.SelfKw, TYPE_ERR_PARAM, "expected `self` after `move`") {
                return 0 - 1
            }
            code = RECEIVER_MOVE
        } else if self.eat(TokenKind.Amp) {
            let is_mut: Bool = self.eat_mut_word()
            if !self.expect(TokenKind.SelfKw, TYPE_ERR_PARAM, "expected `self` after `&`") {
                return 0 - 1
            }
            if is_mut {
                code = RECEIVER_EXCLUSIVE
            } else {
                code = RECEIVER_SHARED
            }
        } else if !self.expect(TokenKind.SelfKw, TYPE_ERR_PARAM, "expected `self`") {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ParamReceiver, start, self.previous_end())
        let set_detail: Bool = self.node_set_detail(node, code)
        let name: String = receiver_name(code)
        let set_name: Bool = self.node_set_name(node, name)
        return node
    }

    /// One regular parameter (`name: Ty`); a trailing `=` is not consumed.
    ///
    /// Returns the `ParamRegular` node, or `-1` after reporting. When the
    /// cursor is at `=` the parameter still returns its node: the wiring slice
    /// parses the default expression (P5) and appends it as the `default`
    /// child of the last `param.N`.
    fn parse_param_node(var self) -> Int {
        if self.at_receiver_token() {
            return self.parse_receiver_node()
        }
        let start: Int = self.current_start()
        let name_index: Int = self.state_pos
        if !self.expect_ident_token(TYPE_ERR_PARAM, "expected parameter name") {
            return 0 - 1
        }
        let name_end: Int = self.previous_end()
        if !self.expect(TokenKind.Colon, TYPE_ERR_PARAM, "expected `:` after parameter name") {
            return 0 - 1
        }
        // `&T` is a read-only borrow parameter: the `&` is consumed here and
        // only the underlying type becomes the `ty` child, with the borrow
        // recorded as a `ParamRegular` flag (mirrors `parse_param_type`).
        var is_borrow: Bool = false
        if self.at(TokenKind.Amp) {
            let borrow_start: Int = self.current_start()
            let borrow_end: Int = self.current_end()
            let consumed_amp: Token = self.bump()
            let is_mut: Bool = self.eat_mut_word()
            if is_mut {
                self.push_error_span(borrow_start, borrow_end, TYPE_ERR_TYPE, "mutable borrow types `&mut T` are not supported yet; use `&T` for a read-only borrow")
            } else {
                is_borrow = true
            }
        }
        let ty: Int = self.parse_type_node()
        if ty < 0 {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ParamRegular, start, name_end)
        let name: String = self.token_text_at(name_index)
        let set_name: Bool = self.node_set_name(node, name)
        let set_aux: Bool = self.node_set_aux_span(node, start, name_end)
        if is_borrow {
            let flagged: Bool = self.node_add_flag(node, ast_flag_borrow())
        }
        let pushed_ty: Int = self.node_push_child(node, "ty", ty)
        return node
    }

    /// `( ... )` parameters, appended as `param.N`.
    ///
    /// Returns `1` when the list ended and `)` was consumed, `0` when a
    /// regular parameter is followed by `=` (the `)` is left to the wiring
    /// slice after the default expression), `-1` on a reported error.
    fn parse_param_list_into(var self, parent: Int) -> Int {
        if !self.expect(TokenKind.LParen, TYPE_ERR_PARAM, "expected `(` before parameter list") {
            return 0 - 1
        }
        var index: Int = 0
        while !self.at(TokenKind.RParen) && !self.at_eof() {
            let param: Int = self.parse_param_node()
            if param < 0 {
                return 0 - 1
            }
            let label: String = self.index_label("param.", index)
            let pushed: Int = self.node_push_child(parent, label, param)
            index = index + 1
            if self.at(TokenKind.Eq) {
                return 0
            }
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        if !self.expect(TokenKind.RParen, TYPE_ERR_PARAM, "expected `)` after parameter list") {
            return 0 - 1
        }
        return 1
    }

    // ---- small arena reads used by this module ---------------------------

    fn node_span_start_of(&self, id: Int) -> Int {
        return ast_arena_node_span_start(self.state_arena, id)
    }

    fn node_span_end_of(&self, id: Int) -> Int {
        return ast_arena_node_span_end(self.state_arena, id)
    }
}

// ---- errors / cursor accessors -------------------------------------------

pub fn type_parser_pos(handle: *mut U8) -> Int {
    let state: TypeState = type_state_read(handle)
    return state.state_pos
}

pub fn type_parser_set_pos(handle: *mut U8, pos: Int) -> Int {
    var state: TypeState = type_state_read(handle)
    state.state_pos = pos
    type_state_write(handle, state)
    return pos
}

pub fn type_parser_token_count(handle: *mut U8) -> Int {
    let state: TypeState = type_state_read(handle)
    let lex: LexOutput = state.state_lex
    return lex.token_count()
}

pub fn type_parser_lex_failed(handle: *mut U8) -> Bool {
    let state: TypeState = type_state_read(handle)
    return state.state_lex_failed
}

pub fn type_parser_depth(handle: *mut U8) -> Int {
    let state: TypeState = type_state_read(handle)
    return state.state_depth
}

pub fn type_parser_max_depth(handle: *mut U8) -> Int {
    let state: TypeState = type_state_read(handle)
    return state.state_max_depth
}

/// Share the main parser's nesting budget with this module.
pub fn type_parser_set_depth(handle: *mut U8, depth: Int) -> Int {
    var state: TypeState = type_state_read(handle)
    state.state_depth = depth
    type_state_write(handle, state)
    return depth
}

/// Read back the deepest nesting this module reached (wiring slice only).
pub fn type_parser_take_max_depth(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    let deepest: Int = state.state_max_depth
    state.state_max_depth = 0
    type_state_write(handle, state)
    return deepest
}

pub fn type_parser_error_count(handle: *mut U8) -> Int {
    let state: TypeState = type_state_read(handle)
    return state.state_errors.len()
}

pub fn type_parser_error_cap() -> Int {
    return TYPE_ERROR_CAP
}

pub fn type_parser_error_start(handle: *mut U8, index: Int) -> Int {
    let state: TypeState = type_state_read(handle)
    let error: TypeError = type_error_at(state.state_errors, index)
    return error.error_start
}

pub fn type_parser_error_end(handle: *mut U8, index: Int) -> Int {
    let state: TypeState = type_state_read(handle)
    let error: TypeError = type_error_at(state.state_errors, index)
    return error.error_end
}

pub fn type_parser_error_code(handle: *mut U8, index: Int) -> Int {
    let state: TypeState = type_state_read(handle)
    let error: TypeError = type_error_at(state.state_errors, index)
    return error.error_code
}

pub fn type_parser_error_message(handle: *mut U8, index: Int) -> String {
    let state: TypeState = type_state_read(handle)
    let error: TypeError = type_error_at(state.state_errors, index)
    let pool: Vec[String] = state.state_message_pool
    let slot: *mut String = pool.get(error.error_message)
    let no_slot: *mut String = none
    if slot == no_slot {
        return empty_string()
    }
    let owned: String = unsafe {
        *slot
    }
    return view(owned).copy()
}

pub fn type_parser_overflowed(handle: *mut U8) -> Bool {
    let state: TypeState = type_state_read(handle)
    return state.state_errors.len() >= TYPE_ERROR_CAP
}

/// Drop every diagnostic (the wiring slice calls this after moving them over).
pub fn type_parser_flush_errors(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    var pool: Vec[String] = state.state_message_pool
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
    pool.clear()
    var errors: Vec[TypeError] = state.state_errors
    let dropped: Int = errors.len()
    errors.clear()
    state.state_message_pool = pool
    state.state_errors = errors
    type_state_write(handle, state)
    return dropped
}

// ---- type / path entry points --------------------------------------------

pub fn type_parser_parse_type(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_type_node()
    type_state_write(handle, state)
    return node
}

/// Parse one type and append it to `parent` under `label` (e.g. "ty"/"ret").
pub fn type_parser_parse_type_into(handle: *mut U8, parent: Int, label: String) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_type_node()
    if node < 0 {
        type_state_write(handle, state)
        let freed: Int = free_string(label)
        return 0 - 1
    }
    let pushed: Int = state.node_push_child(parent, label, node)
    type_state_write(handle, state)
    return node
}

pub fn type_parser_parse_path(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_path_node()
    type_state_write(handle, state)
    return node
}

pub fn type_parser_parse_path_into(handle: *mut U8, parent: Int, label: String) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_path_node()
    if node < 0 {
        type_state_write(handle, state)
        let freed: Int = free_string(label)
        return 0 - 1
    }
    let pushed: Int = state.node_push_child(parent, label, node)
    type_state_write(handle, state)
    return node
}

// ---- generics / where entry points ---------------------------------------

pub fn type_parser_parse_bound_list(handle: *mut U8, parent: Int) -> Bool {
    var state: TypeState = type_state_read(handle)
    let ok: Bool = state.parse_bound_list_into(parent)
    type_state_write(handle, state)
    return ok
}

pub fn type_parser_parse_generic_params(handle: *mut U8, parent: Int) -> Bool {
    var state: TypeState = type_state_read(handle)
    let ok: Bool = state.parse_generic_params_into(parent)
    type_state_write(handle, state)
    return ok
}

pub fn type_parser_parse_where_clause(handle: *mut U8, parent: Int) -> Bool {
    var state: TypeState = type_state_read(handle)
    let ok: Bool = state.parse_where_clause_into(parent)
    type_state_write(handle, state)
    return ok
}

// ---- parameter entry points ----------------------------------------------

pub fn type_parser_parse_receiver(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_receiver_node()
    type_state_write(handle, state)
    return node
}

pub fn type_parser_parse_param(handle: *mut U8) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_param_node()
    type_state_write(handle, state)
    return node
}

pub fn type_parser_parse_param_into(handle: *mut U8, parent: Int, label: String) -> Int {
    var state: TypeState = type_state_read(handle)
    let node: Int = state.parse_param_node()
    if node < 0 {
        type_state_write(handle, state)
        let freed: Int = free_string(label)
        return 0 - 1
    }
    let pushed: Int = state.node_push_child(parent, label, node)
    type_state_write(handle, state)
    return node
}

/// Parse `( ... )` parameters into `parent`; see `parse_param_list_into`.
pub fn type_parser_parse_param_list(handle: *mut U8, parent: Int) -> Int {
    var state: TypeState = type_state_read(handle)
    let result: Int = state.parse_param_list_into(parent)
    type_state_write(handle, state)
    return result
}

// ---- free helpers --------------------------------------------------------

fn receiver_name(code: Int) -> String {
    if code == RECEIVER_MUTABLE {
        return "Mutable"
    }
    if code == RECEIVER_MOVE {
        return "Move"
    }
    if code == RECEIVER_EXCLUSIVE {
        return "Exclusive"
    }
    if code == RECEIVER_SHARED {
        return "Shared"
    }
    return "ReadOnly"
}
