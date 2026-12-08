// Self-hosted parser skeleton (B1 P1, item heads P2a / P2b).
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
// Scope (`parse_module(mode)`), after the P1 / P2a / P2b slices:
//
//   * item heads  - package / use / const / static / type / opaque / extern /
//                   fn / struct / data struct / extern struct / enum /
//                   extern enum / trait / impl / extend, each as one arena
//                   node with its span, name span, flags and item children;
//   * fn surface  - generic parameters and `where` bounds, parameters (regular
//                   and receiver forms), the return-type spelling and the
//                   body; trait / interface functions may omit the body;
//   * `mode = full` / `mode = interface` - a plain function body is required in
//                   full mode and optional in interface mode.
//
// Children still left to later slices: type expressions (`ty`, `ret`,
// `target`, `trait_ty`, tuple payloads) are P3, initializers (`value`,
// `default`) are P5; the token-balanced scans below only find where such a
// spelling ends. Extern *block members* keep the P2a shape: a bare
// `extern "abi" fn` is a `Function` item, an ABI block stays a leaf
// `ExternBlock` with a member count and no children. Nothing here ever panics:
// every loop that can stall forces progress, and the item driver has an
// explicit guard counter.
//
// The state lives behind a `*mut U8` handle, exactly like the arena, so the
// package root (`src/lib.ql`) can re-export the surface and `ql test` can drive
// it from another package.

package selfhost.frontend.parser

use selfhost.frontend.ast.AstNodeKind as AstNodeKind
use selfhost.frontend.ast.{arena_new as ast_arena_new, arena_node_add_flag as ast_arena_node_add_flag, arena_node_aux_span_end as ast_arena_node_aux_span_end, arena_node_aux_span_start as ast_arena_node_aux_span_start, arena_node_child_at as ast_arena_node_child_at, arena_node_child_count as ast_arena_node_child_count, arena_node_child_label as ast_arena_node_child_label, arena_node_kind_name as ast_arena_node_kind_name, arena_node_name as ast_arena_node_name, arena_node_new as ast_arena_node_new, arena_node_push_child as ast_arena_node_push_child, arena_node_set_aux_span as ast_arena_node_set_aux_span, arena_node_set_detail as ast_arena_node_set_detail, arena_node_set_name as ast_arena_node_set_name, arena_node_set_span as ast_arena_node_set_span, arena_node_set_text as ast_arena_node_set_text, arena_node_span_end as ast_arena_node_span_end, arena_node_span_start as ast_arena_node_span_start, arena_node_text as ast_arena_node_text, arena_release as ast_arena_release, flag_async as ast_flag_async, flag_bool_value as ast_flag_bool_value, flag_data as ast_flag_data, flag_extern as ast_flag_extern, flag_for_await as ast_flag_for_await, flag_format_string as ast_flag_format_string, flag_is_align as ast_flag_is_align, flag_move_closure as ast_flag_move_closure, flag_mutable as ast_flag_mutable, flag_opaque as ast_flag_opaque, flag_pointer_const as ast_flag_pointer_const, flag_public as ast_flag_public, flag_rest as ast_flag_rest, flag_terminated as ast_flag_terminated, flag_unsafe as ast_flag_unsafe, level_kind_index as ast_kind_index}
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
use std.string.String.{byte_at, len, view}
use std.string.StringView as StringView
use std.string.StringView.{copy}

// ---- bounds ---------------------------------------------------------------

/// Maximum number of stored parse diagnostics; one more is only a flag.
const PARSER_ERROR_CAP: Int = 32
/// Maximum recursion depth of the parser (the reference parser uses the same).
const PARSER_MAX_NESTING_DEPTH: Int = 64
/// Maximum item iterations before the driver gives up (always terminates).
const PARSER_ITEM_GUARD: Int = 4096

// ---- expression-position modes ---------------------------------------------

/// Ordinary expression position: struct-literal tails are consumed eagerly.
const PARSER_EXPR_ALLOW: Int = 0
/// Head position (`if` / `match` / `while` scrutinee): a struct-literal tail is
/// speculative, so a following `{` starts the head's block instead.
const PARSER_EXPR_HEAD: Int = 1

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

const PARSER_ERR_STRUCT: Int = 19

const PARSER_ERR_ENUM: Int = 20

const PARSER_ERR_TRAIT: Int = 21

const PARSER_ERR_IMPL: Int = 22

const PARSER_ERR_EXTEND: Int = 23

const PARSER_ERR_FIELD: Int = 24

const PARSER_ERR_VARIANT: Int = 25

const PARSER_ERR_RECEIVER: Int = 26

// ---- item body / type scan modes ------------------------------------------

const PARSER_BODY_REQUIRED: Int = 1

const PARSER_BODY_OPTIONAL: Int = 2

/// A function body is forbidden (a bare `extern "abi" fn` declaration).
const PARSER_BODY_FORBIDDEN: Int = 3

/// Type scan stops at `,` and `=` (a parameter type or default value).
const PARSER_TYPE_STOP_PARAM: Int = 1

/// Type scan stops at `,` and `=` (a field type or default value).
const PARSER_TYPE_STOP_FIELD: Int = 2

/// Type scan stops at `where`, `{` and `;` (a return type).
const PARSER_TYPE_STOP_RETURN: Int = 3

/// Type scan stops at `for`, `where` and `{` (an impl / extend type).
const PARSER_TYPE_STOP_IMPL: Int = 4

/// Type scan stops at `:` (the target of a where predicate).
const PARSER_TYPE_STOP_COLON: Int = 5

/// Type scan stops at `,` and `)` (an enum tuple field type).
const PARSER_TYPE_STOP_TUPLE: Int = 6

// ---- enum variant shapes --------------------------------------------------

const PARSER_VARIANT_UNIT: Int = 1

const PARSER_VARIANT_TUPLE: Int = 2

const PARSER_VARIANT_STRUCT: Int = 3

// ---- expression shape modes -----------------------------------------------

/// A `{` after a head path is a struct literal (the reference parser's
/// `StructLiteralMode::Allow`).
const PARSER_STRUCT_LITERAL_ALLOW: Int = 0

/// The head of a call / member chain is projected: `if c { .. }` and
/// `match v { .. }` conditions must never swallow the following block as a
/// struct literal (the reference parser's `StructLiteralMode::HeadProjected`).
const PARSER_STRUCT_LITERAL_HEAD: Int = 1

// ---- additional diagnostic codes ------------------------------------------

const PARSER_ERR_EXPR: Int = 27

const PARSER_ERR_PATTERN: Int = 28

const PARSER_ERR_STMT: Int = 29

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
    /// `1` when the statement being built stored a block tail (no `StmtExpr`).
    state_pending_tail: Int,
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

/// Byte value of `text[index]`, or `0` past the end (never a valid identifier
/// start, so the callers' range checks stay false).
fn byte_value_at(text: String, index: Int) -> Int {
    let found: Option[Int] = text.byte_at(index)
    return match found {
        Option.Some(byte) => byte,
        Option.None => 0,
    }
}

/// The reference parser's `is_binding_name`: a path becomes a binding pattern
/// (`PatternName`) only when its single segment is a plain lower-case word.
/// `Some` / `None` / `Ok` stay `PatternPath`.
fn is_binding_name_text(text: String) -> Bool {
    if text.len() == 0 {
        return false
    }
    let first: Int = byte_value_at(text, 0)
    if first == 95 {
        return true
    }
    if first >= 97 && first <= 122 {
        return true
    }
    return false
}

/// The reference `ql_ast::parse_usize_literal`: decimal, `0x` / `0o` / `0b`
/// with optional `_` separators; `None` (false) when empty or past `usize`.
/// The exact `usize::MAX` boundary is approximated conservatively by digit
/// count, which only changes the diagnostic on adversarial inputs.
fn usize_literal_valid(text: String) -> Bool {
    let width: Int = text.len()
    if width == 0 {
        return false
    }
    var base: Int = 10
    var start: Int = 0
    if width >= 2 && byte_value_at(text, 0) == 48 {
        let marker: Int = byte_value_at(text, 1)
        if marker == 120 || marker == 88 {
            base = 16
            start = 2
        } else if marker == 98 || marker == 66 {
            base = 2
            start = 2
        } else if marker == 111 || marker == 79 {
            base = 8
            start = 2
        }
    }
    if start >= width {
        return false
    }
    var index: Int = start
    var digits: Int = 0
    while index < width {
        let byte: Int = byte_value_at(text, index)
        if byte != 95 {
            var digit: Int = 0 - 1
            if byte >= 48 && byte <= 57 {
                digit = byte - 48
            } else if byte >= 97 && byte <= 102 {
                digit = byte - 87
            } else if byte >= 65 && byte <= 70 {
                digit = byte - 55
            }
            if digit < 0 || digit >= base {
                return false
            }
            digits = digits + 1
        }
        index = index + 1
    }
    if digits == 0 {
        return false
    }
    if base == 10 && digits > 20 {
        return false
    }
    if base == 16 && digits > 16 {
        return false
    }
    if base == 8 && digits > 22 {
        return false
    }
    if base == 2 && digits > 64 {
        return false
    }
    return true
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
    let state: ParseState = ParseState { state_started: false, state_interface: interface_mode, state_source: owned_source, state_lex: lex, state_arena: arena, state_pos: 0, state_depth: 0, state_max_depth: 0, state_guard_hits: 0, state_overflow: false, state_lex_failed: false, state_aborted: false, state_budget_exhausted: false, state_cascade_active: false, state_cascade_start: 0, state_cascade_end: 0, state_package: 0 - 1, state_errors: Vec.new(0), state_message_pool: Vec.new(0), state_marks: Vec.new(0), state_uses: Vec.new(0), state_items: Vec.new(0), state_pending_tail: 0 }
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

    // ---- words ------------------------------------------------------------

    /// True when the token at `index` is the identifier word `word` (`mut` is a
    /// contextual word, not a keyword token, so it is matched by text).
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

    /// True when the token after the cursor is the identifier word `word`.
    fn next_word_is(&self, word: String) -> Bool {
        return self.word_at(self.state_pos + 1, word)
    }

    /// True when `next_word_is("mut")` and the token after it is `self`.
    fn mut_word_ahead(&self) -> Bool {
        if !self.next_word_is("mut") {
            return false
        }
        return self.nth_kind(2) == TokenKind.SelfKw
    }

    /// Consume the contextual `mut` word if it is at the cursor.
    fn eat_mut_word(var self) -> Bool {
        if self.next_word_is("mut") {
            let consumed: Token = self.bump()
            return true
        }
        return false
    }

    /// `&self` / `&mut self` lookahead: the reference parser's
    /// `reference_receiver_ahead`.
    fn reference_receiver_ahead(&self) -> Bool {
        if self.nth_kind(1) == TokenKind.SelfKw {
            return true
        }
        return self.mut_word_ahead()
    }

    /// True when the cursor starts one of the five receiver forms.
    fn at_receiver_start(&self) -> Bool {
        if self.at(TokenKind.SelfKw) {
            return true
        }
        if self.at(TokenKind.Var) && self.nth_kind(1) == TokenKind.SelfKw {
            return true
        }
        if self.at(TokenKind.MoveKw) && self.nth_kind(1) == TokenKind.SelfKw {
            return true
        }
        if self.at(TokenKind.Amp) && self.reference_receiver_ahead() {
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

    /// `use PATH [as ALIAS];` and `use PATH.{a [as b], c};`
    ///
    /// The `Use` node spans the prefix path only (the reference dump anchors it
    /// there); `alias`/`alias_span` are the trailing `as` name. Grouped items
    /// are `UseItem` nodes anchored at their name span with the alias in the
    /// `text` slot and the alias span in the aux slot.
    fn parse_use_decl(var self) -> Int {
        let use_start: Int = self.current_start()
        if !self.expect(TokenKind.Use, PARSER_ERR_USE, "expected `use` declaration") {
            return 0 - 1
        }
        let prefix_start: Int = self.current_start()
        let prefix: Int = self.parse_path()
        if prefix < 0 {
            return 0 - 1
        }
        let use_id: Int = self.make_node(AstNodeKind.Use, prefix_start, self.previous_end())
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
                let name_end: Int = self.previous_end()
                let item_id: Int = self.make_node(AstNodeKind.UseItem, name_start, name_end)
                let name_text: String = self.token_text_at(name_index)
                let set_name: Bool = self.node_set_name(item_id, name_text)
                if self.at(TokenKind.As) {
                    let consumed_as: Token = self.bump()
                    let alias_index: Int = self.state_pos
                    if !self.expect_ident_bare(PARSER_ERR_USE, "expected alias name after `as`") {
                        return 0 - 1
                    }
                    let alias_start: Int = self.token_start_at(alias_index)
                    let alias_end: Int = self.token_end_at(alias_index)
                    let alias_text: String = self.token_text_at(alias_index)
                    let set_alias: Bool = self.node_set_text(item_id, alias_text)
                    let set_aux: Bool = self.node_set_aux_span(item_id, alias_start, alias_end)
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
        } else if self.at(TokenKind.As) {
            let consumed_as: Token = self.bump()
            let alias_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_USE, "expected alias name after `as`") {
                return 0 - 1
            }
            let alias_start: Int = self.token_start_at(alias_index)
            let alias_end: Int = self.token_end_at(alias_index)
            let alias_text: String = self.token_text_at(alias_index)
            let set_alias: Bool = self.node_set_name(use_id, alias_text)
            let set_aux: Bool = self.node_set_aux_span(use_id, alias_start, alias_end)
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi_end: Token = self.bump()
        }
        let unused_start: Int = use_start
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

    // ---- globals / aliases / extern blocks (P2a) --------------------------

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

    /// Skip the rest of a malformed declaration by token balance, stopping at a
    /// depth-zero `;`, the next item keyword, or the closing delimiter of an
    /// enclosing construct. Never reports: the caller decides diagnostics.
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
    /// `const NAME: Type [= value];` and `static NAME: Type [= value];`
    fn parse_global_decl(var self, kind: AstNodeKind, item_start: Int, visibility: Int) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_GLOBAL, "expected global name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let global_id: Int = self.make_node(kind, item_start, name_end)
        let set_name: Bool = self.node_set_name(global_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(global_id, name_start, name_end)
        if visibility != 0 {
            let added: Bool = self.node_add_flag(global_id, ast_flag_public())
        }
        if !self.expect(TokenKind.Colon, PARSER_ERR_GLOBAL, "expected `:` after global name") {
            return 0 - 1
        }
        let ty: Int = self.parse_type_node()
        if ty < 0 {
            return 0 - 1
        }
        let pushed_ty: Int = self.node_push_child(global_id, "ty", ty)
        if self.at(TokenKind.Eq) {
            let consumed_eq: Token = self.bump()
            let value: Int = self.parse_expr_node()
            if value < 0 {
                return 0 - 1
            }
            let pushed_value: Int = self.node_push_child(global_id, "value", value)
        } else if self.state_interface {
            let placeholder: Int = self.make_node(AstNodeKind.ExprNone, 0, 0)
            let pushed_placeholder: Int = self.node_push_child(global_id, "value", placeholder)
        } else {
            self.fail_expected(PARSER_ERR_GLOBAL, "expected `=` after global type")
            return 0 - 1
        }
        if self.at(TokenKind.Semi) {
            let consumed_semi: Token = self.bump()
        }
        let set_span: Bool = self.node_set_span(global_id, item_start, self.previous_end())
        return global_id
    }

    /// `type NAME[G] = Type;` and `opaque type NAME[G] = Type;`
    ///
    /// Alias span is carried by the node aux slot (no alias node yet); the
    /// generic parameter list is validated for balance and skipped, `ty` is
    /// P3 work. `is_opaque` is the leading `opaque` keyword, not a character.
    /// `type NAME[G] = Type;` and `opaque type NAME[G] = Type;`
    fn parse_type_alias(var self, item_start: Int, visibility: Int, is_opaque: Bool) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_TYPE_ALIAS, "expected type alias name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let alias_id: Int = self.make_node(AstNodeKind.TypeAlias, item_start, name_end)
        let set_name: Bool = self.node_set_name(alias_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(alias_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(alias_id, ast_flag_public())
        }
        if is_opaque {
            let added_opaque: Bool = self.node_add_flag(alias_id, ast_flag_opaque())
        }
        if !self.parse_generic_params(alias_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.Eq, PARSER_ERR_TYPE_ALIAS, "expected `=` in type alias") {
            return 0 - 1
        }
        let ty: Int = self.parse_type_node()
        if ty < 0 {
            return 0 - 1
        }
        let pushed_ty: Int = self.node_push_child(alias_id, "ty", ty)
        if self.at(TokenKind.Semi) {
            let consumed_semi: Token = self.bump()
        }
        let set_span: Bool = self.node_set_span(alias_id, item_start, self.previous_end())
        return alias_id
    }

    /// `extern "abi" { [pub] [unsafe] fn ...; ... }`
    ///
    /// The block node carries the ABI text and the function count (`detail`).
    /// Members inside the block are still skipped by token balance here (their
    /// `Function` nodes are P3 work), so this node keeps its exact P2a shape.
    /// A bare `extern "abi" [unsafe] fn f();` is a `Function` item in the Rust
    /// front end and is recorded by `parse_extern_function` below.
    /// `extern "abi" { [pub] [unsafe] fn ...; ... }`
    ///
    /// The block node carries the ABI text and the function count (`detail`).
    /// Every member is a full `Function` node with the ABI in its `text` slot,
    /// no body and a lenient trailing `;`. A bare `extern "abi" fn f();` is a
    /// `Function` item instead of a block.
    fn parse_extern_item(var self, item_start: Int, visibility: Int, is_async: Bool, is_unsafe: Bool) -> Int {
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
        if !self.at(TokenKind.LBrace) {
            let abi_text: String = self.token_text_at(abi_index)
            return self.parse_extern_function(item_start, visibility, is_unsafe, abi_text)
        }
        let consumed_open: Token = self.bump()
        let block_end: Int = self.current_start()
        let block_id: Int = self.make_node(AstNodeKind.ExternBlock, item_start, block_end)
        let abi_text: String = self.token_text_at(abi_index)
        let set_text: Bool = self.node_set_text(block_id, abi_text)
        if visibility != 0 {
            let added: Bool = self.node_add_flag(block_id, ast_flag_public())
        }
        var functions: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let before: Int = self.state_pos
            var member_visibility: Int = 0
            if self.eat(TokenKind.Pub) {
                member_visibility = 1
            }
            var fn_is_unsafe: Bool = false
            var modifying: Bool = true
            while modifying {
                if self.at(TokenKind.LegacyAsync) {
                    let error_start: Int = self.current_start()
                    let error_end: Int = self.current_end()
                    let consumed_async: Token = self.bump()
                    self.push_error_span(error_start, error_end, PARSER_ERR_ASYNC, "`async fn` was removed from the language: write `fn` and start work with `go f(args)`")
                } else if self.at(TokenKind.Unsafe) && !fn_is_unsafe {
                    let consumed_unsafe: Token = self.bump()
                    fn_is_unsafe = true
                } else {
                    modifying = false
                }
            }
            let function_start: Int = self.current_start()
            if !self.at(TokenKind.Fn) {
                self.fail_expected(PARSER_ERR_EXTERN, "expected `fn` in extern block")
                self.skip_to_member_end(TokenKind.RBrace)
            } else {
                let consumed_fn: Token = self.bump()
                let member_abi: String = self.token_text_at(abi_index)
                let member_unsafe: Bool = is_unsafe || fn_is_unsafe
                let function_id: Int = self.parse_function_decl(function_start, member_visibility, false, member_unsafe, true, member_abi, PARSER_BODY_FORBIDDEN)
                if function_id < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("function.", functions)
                let pushed_function: Int = self.node_push_child(block_id, label, function_id)
                functions = functions + 1
                if self.at(TokenKind.Semi) {
                    let consumed_semi: Token = self.bump()
                }
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        if !self.expect(TokenKind.RBrace, PARSER_ERR_EXTERN, "expected `}` after extern block") {
            return 0 - 1
        }
        let set_detail: Bool = self.node_set_detail(block_id, functions)
        let set_span: Bool = self.node_set_span(block_id, item_start, self.previous_end())
        return block_id
    }

    /// A bare `extern "abi" [unsafe] fn f(...);`: a `Function` item with the ABI
    /// in `text`, no body child and a lenient trailing `;` (the reference ends
    /// each extern declaration with `FunctionBodyMode::Forbidden` and eats a
    /// missing `;` without a diagnostic).
    /// A bare `extern "abi" [pub] [unsafe] fn f(...);`: a `Function` item with
    /// the ABI in `text` and an optional body (the reference body mode).
    fn parse_extern_function(var self, item_start: Int, visibility: Int, is_unsafe: Bool, abi_text: String) -> Int {
        let unused_start: Int = item_start
        var member_visibility: Int = visibility
        if self.eat(TokenKind.Pub) {
            member_visibility = 1
        }
        var fn_is_unsafe: Bool = false
        var modifying: Bool = true
        while modifying {
            if self.at(TokenKind.LegacyAsync) {
                let error_start: Int = self.current_start()
                let error_end: Int = self.current_end()
                let consumed_async: Token = self.bump()
                self.push_error_span(error_start, error_end, PARSER_ERR_ASYNC, "`async fn` was removed from the language: write `fn` and start work with `go f(args)`")
            } else if self.at(TokenKind.Unsafe) && !fn_is_unsafe {
                let consumed_unsafe: Token = self.bump()
                fn_is_unsafe = true
            } else {
                modifying = false
            }
        }
        let function_start: Int = self.current_start()
        if !self.at(TokenKind.Fn) {
            self.fail_expected(PARSER_ERR_EXTERN, "expected `fn` after extern ABI")
            let freed_abi: Int = free_string(abi_text)
            self.skip_item_tail()
            if self.at(TokenKind.Semi) {
                let consumed_semi: Token = self.bump()
            }
            return 0 - 1
        }
        let consumed_fn: Token = self.bump()
        let member_unsafe: Bool = is_unsafe || fn_is_unsafe
        return self.parse_function_decl(function_start, member_visibility, false, member_unsafe, true, abi_text, PARSER_BODY_OPTIONAL)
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

    // ---- member recovery --------------------------------------------------

    /// Skip a malformed member up to the next `closing`, a `,` or the start of
    /// a new item at depth zero, then mark the recovery point for the cascade
    /// guard. Consumes at least one token when it recovers, so callers that
    /// loop must still force progress; never recurses, so it always terminates.
    fn skip_to_member_end(var self, closing: TokenKind) -> Void {
        var depth: Int = 0
        while !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 && (kind == closing || kind == TokenKind.Comma || self.at_item_start()) {
                self.guard_cascade_here()
                return
            }
            let consumed: Token = self.bump()
            if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                depth = depth + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                if depth > 0 {
                    depth = depth - 1
                } else {
                    self.guard_cascade_here()
                    return
                }
            }
        }
        return
    }

    // ---- type spelling scan -----------------------------------------------

    /// Skip one type spelling and report where it ends, without building a
    /// type node (the type tree is P3 work).
    ///
    /// The scan stops at the `mode` terminator, at any unbalanced closing
    /// delimiter, or at EOF; `[]` / `()` / `{}` groups are consumed whole, so
    /// `[Int; 2]`, `(Int, Int)` and `fn(Int) -> Int` never stop it early.
    /// Returns false when the cursor is already on a terminator (an empty type).
    fn scan_type_tokens(var self, mode: Int) -> Bool {
        var consumed: Int = 0
        var done: Bool = false
        while !done && !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                done = true
            } else if mode == PARSER_TYPE_STOP_PARAM && (kind == TokenKind.Comma || kind == TokenKind.Eq) {
                done = true
            } else if mode == PARSER_TYPE_STOP_FIELD && (kind == TokenKind.Comma || kind == TokenKind.Eq) {
                done = true
            } else if mode == PARSER_TYPE_STOP_TUPLE && kind == TokenKind.Comma {
                done = true
            } else if mode == PARSER_TYPE_STOP_RETURN && (kind == TokenKind.Where || kind == TokenKind.LBrace || kind == TokenKind.Semi) {
                done = true
            } else if mode == PARSER_TYPE_STOP_IMPL && (kind == TokenKind.For || kind == TokenKind.Where || kind == TokenKind.LBrace) {
                done = true
            } else if mode == PARSER_TYPE_STOP_COLON && kind == TokenKind.Colon {
                done = true
            } else if kind == TokenKind.LParen || kind == TokenKind.LBracket || kind == TokenKind.LBrace {
                let closed_group: Bool = self.skip_group()
                consumed = consumed + 1
            } else {
                let consumed_token: Token = self.bump()
                consumed = consumed + 1
            }
        }
        return consumed > 0
    }

    /// Body mode of a plain function: required in full mode, optional in
    /// interface mode (trait methods and bare `extern` functions are optional
    /// in both modes and pass `PARSER_BODY_OPTIONAL` explicitly).
    fn function_body_mode(&self) -> Int {
        if self.state_interface {
            return PARSER_BODY_OPTIONAL
        }
        return PARSER_BODY_REQUIRED
    }

    // ---- generics / bounds / where ---------------------------------------

    /// `[T: A + B, U]`: one `GenericParam` per parameter, `bound.N` children.
    /// `[T: A + B, U]`: one `GenericParam` per parameter, `bound.N` children.
    fn parse_generic_params(var self, parent: Int) -> Bool {
        if !self.eat(TokenKind.LBracket) {
            return true
        }
        var index: Int = 0
        while !self.at(TokenKind.RBracket) && !self.at_eof() {
            let before: Int = self.state_pos
            let name_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_GENERICS, "expected generic parameter name") {
                self.skip_to_member_end(TokenKind.RBracket)
                return false
            }
            let name_start: Int = self.token_start_at(name_index)
            let name_end: Int = self.token_end_at(name_index)
            let name_text: String = self.token_text_at(name_index)
            let generic_id: Int = self.make_node(AstNodeKind.GenericParam, name_start, name_end)
            let set_name: Bool = self.node_set_name(generic_id, name_text)
            let set_aux: Bool = self.node_set_aux_span(generic_id, name_start, name_end)
            if self.at(TokenKind.Colon) {
                let consumed_colon: Token = self.bump()
                if !self.parse_bound_list(generic_id) {
                    self.skip_to_member_end(TokenKind.RBracket)
                    return false
                }
            }
            let label: String = self.index_label("generic.", index)
            let pushed: Int = self.node_push_child(parent, label, generic_id)
            index = index + 1
            if !self.eat(TokenKind.Comma) {
                break
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        if !self.expect(TokenKind.RBracket, PARSER_ERR_GENERICS, "expected `]` after generic parameters") {
            return false
        }
        return true
    }

    /// `A + B + c.d`: one `Path` node per bound, pushed as `bound.N`.
    /// `A + B`: one `bound.N` `Path` child per bound.
    fn parse_bound_list(var self, parent: Int) -> Bool {
        var index: Int = 0
        var more: Bool = true
        while more {
            let path: Int = self.parse_path()
            if path < 0 {
                return false
            }
            let label: String = self.index_label("bound.", index)
            let pushed: Int = self.node_push_child(parent, label, path)
            index = index + 1
            more = self.eat(TokenKind.Plus)
        }
        return true
    }

    /// `where T: A + B, U: C`: one `WherePredicate` per entry, pushed as
    /// `where.N`. The predicate node spans its target type; the `target` type
    /// child is P3 work and the `bound.N` children are `Path` nodes.
    /// `where T: A + B, U: C`: one `WherePredicate` per predicate.
    fn parse_where_clause(var self, parent: Int) -> Bool {
        if !self.eat(TokenKind.Where) {
            return true
        }
        var index: Int = 0
        while !self.at(TokenKind.LBrace) && !self.at(TokenKind.Semi) && !self.at_eof() && !self.at(TokenKind.RParen) {
            let before: Int = self.state_pos
            let target_start: Int = self.current_start()
            let target: Int = self.parse_type_node()
            if target < 0 {
                return false
            }
            if !self.expect(TokenKind.Colon, PARSER_ERR_WHERE, "expected `:` in where predicate") {
                return false
            }
            let predicate_id: Int = self.make_node(AstNodeKind.WherePredicate, target_start, self.previous_end())
            let pushed_target: Int = self.node_push_child(predicate_id, "target", target)
            if !self.parse_bound_list(predicate_id) {
                return false
            }
            let label: String = self.index_label("where.", index)
            let pushed: Int = self.node_push_child(parent, label, predicate_id)
            index = index + 1
            if !self.eat(TokenKind.Comma) {
                break
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        return true
    }

    // ---- parameters -------------------------------------------------------

    /// One receiver form as a `ParamReceiver` node; `detail` is the receiver
    /// code (1 readonly / 2 mutable / 3 move / 4 exclusive / 5 shared).
    fn parse_receiver_param(var self) -> Int {
        let start: Int = self.current_start()
        var code: Int = 1
        if self.at(TokenKind.Var) {
            let consumed_var: Token = self.bump()
            if !self.expect(TokenKind.SelfKw, PARSER_ERR_RECEIVER, "expected `self` after `var`") {
                return 0 - 1
            }
            code = 2
        } else if self.at(TokenKind.MoveKw) {
            let consumed_move: Token = self.bump()
            if !self.expect(TokenKind.SelfKw, PARSER_ERR_RECEIVER, "expected `self` after `move`") {
                return 0 - 1
            }
            code = 3
        } else if self.at(TokenKind.Amp) {
            let consumed_amp: Token = self.bump()
            if self.eat_mut_word() {
                code = 4
            } else {
                code = 5
            }
            if !self.expect(TokenKind.SelfKw, PARSER_ERR_RECEIVER, "expected `self` after `&`") {
                return 0 - 1
            }
        } else if !self.expect(TokenKind.SelfKw, PARSER_ERR_RECEIVER, "expected `self`") {
            return 0 - 1
        }
        let end: Int = self.previous_end()
        let receiver_id: Int = self.make_node(AstNodeKind.ParamReceiver, start, end)
        let set_detail: Bool = self.node_set_detail(receiver_id, code)
        return receiver_id
    }

    /// `( param, ... )`: receiver forms and `name: Type [= default]`, pushed as
    /// `param.N`. The `ty` / `default` children are P3 / P5 work.
    /// `( param, ... )`: receiver forms and `name: Type [= default]`, pushed as
    /// `param.N`, with `ty` / `default` children.
    fn parse_param_list(var self, parent: Int) -> Bool {
        let consumed_open: Token = self.bump()
        var index: Int = 0
        while !self.at(TokenKind.RParen) && !self.at_eof() {
            let before: Int = self.state_pos
            if self.at_receiver_start() {
                let receiver_id: Int = self.parse_receiver_param()
                if receiver_id < 0 {
                    self.skip_to_member_end(TokenKind.RParen)
                    return false
                }
                let receiver_label: String = self.index_label("param.", index)
                let pushed_receiver: Int = self.node_push_child(parent, receiver_label, receiver_id)
                index = index + 1
            } else {
                let name_index: Int = self.state_pos
                if !self.expect_ident_bare(PARSER_ERR_PARAMS, "expected parameter name") {
                    self.skip_to_member_end(TokenKind.RParen)
                    return false
                }
                let name_start: Int = self.token_start_at(name_index)
                let name_end: Int = self.token_end_at(name_index)
                let name_text: String = self.token_text_at(name_index)
                let param_id: Int = self.make_node(AstNodeKind.ParamRegular, name_start, name_end)
                let set_name: Bool = self.node_set_name(param_id, name_text)
                let set_aux: Bool = self.node_set_aux_span(param_id, name_start, name_end)
                let param_label: String = self.index_label("param.", index)
                let pushed_param: Int = self.node_push_child(parent, param_label, param_id)
                index = index + 1
                if !self.expect(TokenKind.Colon, PARSER_ERR_PARAMS, "expected `:` after parameter name") {
                    self.skip_to_member_end(TokenKind.RParen)
                    return false
                }
                let ty: Int = self.parse_type_node()
                if ty < 0 {
                    self.skip_to_member_end(TokenKind.RParen)
                    return false
                }
                let pushed_ty: Int = self.node_push_child(param_id, "ty", ty)
                if self.at(TokenKind.Eq) {
                    let consumed_eq: Token = self.bump()
                    let default: Int = self.parse_expr_node()
                    if default < 0 {
                        self.skip_to_member_end(TokenKind.RParen)
                        return false
                    }
                    let pushed_default: Int = self.node_push_child(param_id, "default", default)
                }
            }
            if !self.eat(TokenKind.Comma) {
                break
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        if !self.expect(TokenKind.RParen, PARSER_ERR_PARAMS, "expected `)` after parameter list") {
            return false
        }
        return true
    }

    // ---- struct / field ---------------------------------------------------

    /// `opaque` or `pub [opaque]` before a field name; true when the field is
    /// opaque (the reference stores `is_pub = !is_opaque`).
    fn eat_opaque_field_modifier(var self) -> Bool {
        if self.eat(TokenKind.Opaque) {
            return true
        }
        let consumed_pub: Bool = self.eat(TokenKind.Pub)
        return self.eat(TokenKind.Opaque)
    }

    /// `{ field: Type [= default], ... }` up to (not including) the `}`.
    ///
    /// Each field is a `Field` node whose span is its name span (the reference
    /// dump anchors the field at the name) and carries the public flag.
    /// `{ field: Type [= default], ... }` up to (not including) the `}`.
    ///
    /// Each field is a `Field` node whose span is its name span and whose
    /// public flag is `!is_opaque`, with `ty` / `default` children.
    fn parse_field_list(var self, parent: Int, allow_default: Bool) -> Bool {
        var index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let before: Int = self.state_pos
            let is_opaque: Bool = self.eat_opaque_field_modifier()
            let name_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_FIELD, "expected field name") {
                self.skip_to_member_end(TokenKind.RBrace)
                return false
            }
            let name_start: Int = self.token_start_at(name_index)
            let name_end: Int = self.token_end_at(name_index)
            let name_text: String = self.token_text_at(name_index)
            let field_id: Int = self.make_node(AstNodeKind.Field, name_start, name_end)
            let set_name: Bool = self.node_set_name(field_id, name_text)
            let set_aux: Bool = self.node_set_aux_span(field_id, name_start, name_end)
            if !is_opaque {
                let added_public: Bool = self.node_add_flag(field_id, ast_flag_public())
            }
            let label: String = self.index_label("field.", index)
            let pushed: Int = self.node_push_child(parent, label, field_id)
            index = index + 1
            if !self.expect(TokenKind.Colon, PARSER_ERR_FIELD, "expected `:` after field name") {
                self.skip_to_member_end(TokenKind.RBrace)
                return false
            }
            let ty: Int = self.parse_type_node()
            if ty < 0 {
                self.skip_to_member_end(TokenKind.RBrace)
                return false
            }
            let pushed_ty: Int = self.node_push_child(field_id, "ty", ty)
            if allow_default && self.at(TokenKind.Eq) {
                let consumed_eq: Token = self.bump()
                let default: Int = self.parse_expr_node()
                if default < 0 {
                    self.skip_to_member_end(TokenKind.RBrace)
                    return false
                }
                let pushed_default: Int = self.node_push_child(field_id, "default", default)
            }
            if !self.eat(TokenKind.Comma) {
                break
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        return true
    }

    // ---- struct item ------------------------------------------------------

    /// `[pub] [extern] [data] struct Name[G] { fields }`.
    /// `[pub] [extern] [data] struct Name[G] { fields }`.
    fn parse_struct_item(var self, item_start: Int, visibility: Int, is_extern: Bool, is_data: Bool) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_STRUCT, "expected struct name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let struct_id: Int = self.make_node(AstNodeKind.Struct, item_start, name_end)
        let set_name: Bool = self.node_set_name(struct_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(struct_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(struct_id, ast_flag_public())
        }
        if is_extern {
            let added_extern: Bool = self.node_add_flag(struct_id, ast_flag_extern())
        }
        if is_data {
            let added_data: Bool = self.node_add_flag(struct_id, ast_flag_data())
        }
        if !self.parse_generic_params(struct_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_STRUCT, "expected `{` after struct name") {
            return 0 - 1
        }
        if !self.parse_field_list(struct_id, true) {
            return 0 - 1
        }
        if !self.expect(TokenKind.RBrace, PARSER_ERR_STRUCT, "expected `}` after struct fields") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(struct_id, item_start, self.previous_end())
        return struct_id
    }

    // ---- enum item --------------------------------------------------------

    /// One enum variant: `Name`, `Name(Type, ...)` or `Name { fields }`.
    ///
    /// `detail` records the shape (`PARSER_VARIANT_UNIT` / `_TUPLE` / `_STRUCT`);
    /// tuple payload types are P3 work, struct payloads push real `Field` nodes.
    /// One enum variant: `name`, `name(types)` or `name { fields }`.
    fn parse_enum_variant(var self, parent: Int, index: Int) -> Bool {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_VARIANT, "expected enum variant name") {
            return false
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let variant_id: Int = self.make_node(AstNodeKind.EnumVariant, name_start, name_end)
        let set_name: Bool = self.node_set_name(variant_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(variant_id, name_start, name_end)
        var shape: Int = PARSER_VARIANT_UNIT
        if self.at(TokenKind.LParen) {
            shape = PARSER_VARIANT_TUPLE
            let consumed_open: Token = self.bump()
            var tuple_index: Int = 0
            while !self.at(TokenKind.RParen) && !self.at_eof() {
                let before: Int = self.state_pos
                let ty: Int = self.parse_type_node()
                if ty < 0 {
                    return false
                }
                let label: String = self.index_label("tuple.", tuple_index)
                let pushed: Int = self.node_push_child(variant_id, label, ty)
                tuple_index = tuple_index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
                if self.state_pos == before {
                    let forced: Token = self.bump()
                }
            }
            if !self.expect(TokenKind.RParen, PARSER_ERR_VARIANT, "expected `)` after enum tuple fields") {
                return false
            }
        } else if self.at(TokenKind.LBrace) {
            shape = PARSER_VARIANT_STRUCT
            let consumed_open: Token = self.bump()
            if !self.parse_field_list(variant_id, true) {
                return false
            }
            if !self.expect(TokenKind.RBrace, PARSER_ERR_VARIANT, "expected `}` after enum named fields") {
                return false
            }
        }
        let set_detail: Bool = self.node_set_detail(variant_id, shape)
        let label: String = self.index_label("variant.", index)
        let pushed: Int = self.node_push_child(parent, label, variant_id)
        return true
    }

    /// `[pub] [extern] enum Name[G] { A, B(Int), C { x: Int } }`.
    /// `[pub] [extern] enum Name[G] { Variant, ... }`.
    fn parse_enum_item(var self, item_start: Int, visibility: Int, is_extern: Bool) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_ENUM, "expected enum name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let enum_id: Int = self.make_node(AstNodeKind.Enum, item_start, name_end)
        let set_name: Bool = self.node_set_name(enum_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(enum_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(enum_id, ast_flag_public())
        }
        if is_extern {
            let added_extern: Bool = self.node_add_flag(enum_id, ast_flag_extern())
        }
        if !self.parse_generic_params(enum_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_ENUM, "expected `{` after enum name") {
            return 0 - 1
        }
        var index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let before: Int = self.state_pos
            if !self.parse_enum_variant(enum_id, index) {
                return 0 - 1
            }
            index = index + 1
            let consumed_comma: Bool = self.eat(TokenKind.Comma)
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        if !self.expect(TokenKind.RBrace, PARSER_ERR_ENUM, "expected `}` after enum body") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(enum_id, item_start, self.previous_end())
        return enum_id
    }

    // ---- trait / impl / extend -------------------------------------------

    /// `[pub] trait Name[G] { [pub] fn ...; }`.
    /// `[pub] trait Name[G] { fn ... }`.
    fn parse_trait_item(var self, item_start: Int, visibility: Int) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_TRAIT, "expected trait name") {
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let trait_id: Int = self.make_node(AstNodeKind.Trait, item_start, name_end)
        let set_name: Bool = self.node_set_name(trait_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(trait_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(trait_id, ast_flag_public())
        }
        if !self.parse_generic_params(trait_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_TRAIT, "expected `{` after trait name") {
            return 0 - 1
        }
        if !self.parse_method_list(trait_id, PARSER_ERR_TRAIT, PARSER_BODY_OPTIONAL, true, "expected `fn` in trait body", "expected `}` after trait body") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(trait_id, item_start, self.previous_end())
        return trait_id
    }

    /// Body mode of an impl/extend/trait member: required in full mode,
    /// optional in interface mode.
    fn member_body_mode(&self) -> Int {
        if self.state_interface {
            return PARSER_BODY_OPTIONAL
        }
        return PARSER_BODY_REQUIRED
    }

    /// `impl[G] Target { fn ... }` and `impl[G] Trait for Target { fn ... }`.
    fn parse_impl_item(var self, item_start: Int) -> Int {
        let impl_id: Int = self.make_node(AstNodeKind.Impl, item_start, item_start)
        if !self.parse_generic_params(impl_id) {
            return 0 - 1
        }
        let first: Int = self.parse_type_node()
        if first < 0 {
            return 0 - 1
        }
        var trait_ty: Int = 0 - 1
        var target: Int = first
        if self.at(TokenKind.For) {
            let consumed_for: Token = self.bump()
            trait_ty = first
            let for_target: Int = self.parse_type_node()
            if for_target < 0 {
                return 0 - 1
            }
            target = for_target
        }
        if trait_ty >= 0 {
            let pushed_trait_ty: Int = self.node_push_child(impl_id, "trait_ty", trait_ty)
        }
        let pushed_target: Int = self.node_push_child(impl_id, "target", target)
        if !self.parse_where_clause(impl_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_IMPL, "expected `{` after impl header") {
            return 0 - 1
        }
        let member_body: Int = self.member_body_mode()
        if !self.parse_method_list(impl_id, PARSER_ERR_IMPL, member_body, false, "expected `fn` in impl block", "expected `}` after impl block") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(impl_id, item_start, self.previous_end())
        return impl_id
    }

    /// `extend[G] Type where ... { methods }`. A `[` at the cursor opens a
    /// generic parameter list only when the brackets hold a parameter list;
    /// `extend [Int; 2]` must read the bracket as the array type instead
    /// (`extend_generics_ahead` mirrors the reference parser's backtracking).
    /// `extend[G] Target { fn ... }`.
    fn parse_extend_item(var self, item_start: Int) -> Int {
        let extend_id: Int = self.make_node(AstNodeKind.Extend, item_start, item_start)
        var has_generics: Bool = false
        if self.at(TokenKind.LBracket) {
            has_generics = self.extend_generics_ahead()
        }
        if has_generics {
            if !self.parse_generic_params(extend_id) {
                return 0 - 1
            }
        }
        let target: Int = self.parse_type_node()
        if target < 0 {
            return 0 - 1
        }
        let pushed_target: Int = self.node_push_child(extend_id, "target", target)
        if !self.parse_where_clause(extend_id) {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_EXTEND, "expected `{` after extend target") {
            return 0 - 1
        }
        let member_body: Int = self.member_body_mode()
        if !self.parse_method_list(extend_id, PARSER_ERR_EXTEND, member_body, false, "expected `fn` in extend block", "expected `}` after extend block") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(extend_id, item_start, self.previous_end())
        return extend_id
    }

    /// Lookahead for `extend`: true when the `[` at the cursor starts a generic
    /// parameter list (`[T]`, `[T: A + B, U]`) and false when it starts an array
    /// type (`[Int; 2]`). Pure lookahead: consumes nothing and reports nothing.
    fn extend_generics_ahead(&self) -> Bool {
        var offset: Int = 1
        var guard: Int = 0
        while guard < 256 {
            let kind: TokenKind = self.nth_kind(offset)
            if kind == TokenKind.RBracket {
                return true
            }
            if kind != TokenKind.Ident {
                return false
            }
            offset = offset + 1
            if self.nth_kind(offset) == TokenKind.Colon {
                offset = offset + 1
                if self.nth_kind(offset) != TokenKind.Ident {
                    return false
                }
                offset = self.skip_lookahead_path(offset)
                while self.nth_kind(offset) == TokenKind.Plus {
                    offset = offset + 1
                    if self.nth_kind(offset) != TokenKind.Ident {
                        return false
                    }
                    offset = self.skip_lookahead_path(offset)
                }
            }
            if self.nth_kind(offset) == TokenKind.Comma {
                offset = offset + 1
            } else if self.nth_kind(offset) == TokenKind.RBracket {
                return true
            } else {
                return false
            }
            guard = guard + 1
        }
        return false
    }

    /// Advance a lookahead offset past `ident { . ident }` and return the offset
    /// of the token after the path.
    fn skip_lookahead_path(&self, offset: Int) -> Int {
        var cursor: Int = offset + 1
        while self.nth_kind(cursor) == TokenKind.Dot {
            cursor = cursor + 1
            if self.nth_kind(cursor) != TokenKind.Ident {
                return cursor
            }
            cursor = cursor + 1
        }
        return cursor
    }

    /// `{ [pub] fn ... }` up to (not including) the closing `}`: one method per
    /// `Function` node, pushed as `method.N`. Trait methods are optional-bodied;
    /// impl / extend methods required in full mode, optional in interface mode.
    /// Trait/impl/extend members: `[pub] [unsafe] fn ...`, pushed as `method.N`.
    fn parse_method_list(var self, parent: Int, code: Int, body_mode: Int, eat_semi: Bool, fn_message: String, close_message: String) -> Bool {
        var index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let before: Int = self.state_pos
            var visibility: Int = 0
            if self.eat(TokenKind.Pub) {
                visibility = 1
            }
            var is_unsafe: Bool = false
            var modifying: Bool = true
            while modifying {
                if self.at(TokenKind.LegacyAsync) {
                    let error_start: Int = self.current_start()
                    let error_end: Int = self.current_end()
                    let consumed_async: Token = self.bump()
                    self.push_error_span(error_start, error_end, PARSER_ERR_ASYNC, "`async fn` was removed from the language: write `fn` and start work with `go f(args)`")
                } else if self.at(TokenKind.Unsafe) && !is_unsafe {
                    let consumed_unsafe: Token = self.bump()
                    is_unsafe = true
                } else {
                    modifying = false
                }
            }
            let function_start: Int = self.current_start()
            if !self.at(TokenKind.Fn) {
                self.fail_expected(code, fn_message)
                self.skip_to_member_end(TokenKind.RBrace)
            } else {
                let consumed_fn: Token = self.bump()
                let empty_abi: String = empty_string()
                let method_id: Int = self.parse_function_decl(function_start, visibility, false, is_unsafe, false, empty_abi, body_mode)
                if method_id < 0 {
                    return false
                }
                let label: String = self.index_label("method.", index)
                let pushed: Int = self.node_push_child(parent, label, method_id)
                index = index + 1
                if eat_semi {
                    if self.at(TokenKind.Semi) {
                        let consumed_semi: Token = self.bump()
                    }
                }
            }
            if self.state_pos == before {
                let forced: Token = self.bump()
            }
        }
        if !self.expect(TokenKind.RBrace, code, close_message) {
            return false
        }
        return true
    }

    // ---- items ------------------------------------------------------------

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
            let empty_abi: String = empty_string()
            let body_mode: Int = self.function_body_mode()
            return self.parse_function_decl(start, visibility, is_async, is_unsafe, false, empty_abi, body_mode)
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
        if self.at(TokenKind.Struct) {
            let consumed_struct: Token = self.bump()
            return self.parse_struct_item(start, visibility, false, false)
        }
        if self.at(TokenKind.Data) {
            let consumed_data: Token = self.bump()
            if !self.expect(TokenKind.Struct, PARSER_ERR_STRUCT, "expected `struct` after `data` (`data` is a reserved keyword: `data struct` declares a copyable struct)") {
                return 0 - 1
            }
            return self.parse_struct_item(start, visibility, false, true)
        }
        if self.at(TokenKind.Enum) {
            let consumed_enum: Token = self.bump()
            return self.parse_enum_item(start, visibility, false)
        }
        if self.at(TokenKind.Trait) {
            let consumed_trait: Token = self.bump()
            return self.parse_trait_item(start, visibility)
        }
        if self.at(TokenKind.Impl) {
            let consumed_impl: Token = self.bump()
            return self.parse_impl_item(start)
        }
        if self.at(TokenKind.Extend) {
            let consumed_extend: Token = self.bump()
            return self.parse_extend_item(start)
        }
        if self.at(TokenKind.Extern) {
            let consumed_extern: Token = self.bump()
            // `extern struct` / `extern data struct` / `extern enum`: no ABI
            // string, a bridge-copied layout type (`is_extern` flag).
            if self.at(TokenKind.Struct) || self.at(TokenKind.Data) {
                let is_data: Bool = self.eat(TokenKind.Data)
                if !self.expect(TokenKind.Struct, PARSER_ERR_STRUCT, "expected `struct` after `extern data`") {
                    return 0 - 1
                }
                return self.parse_struct_item(start, visibility, true, is_data)
            }
            if self.at(TokenKind.Enum) {
                let consumed_enum: Token = self.bump()
                return self.parse_enum_item(start, visibility, true)
            }
            return self.parse_extern_item(start, visibility, is_async, is_unsafe)
        }
        if is_async || is_unsafe {
            self.push_error_here(PARSER_ERR_ITEM_MODIFIER, "expected `fn` after item modifier")
            return 0 - 1
        }
        self.push_error_here(PARSER_ERR_ITEM, "expected item declaration")
        return 0 - 1
    }

    /// `[vis] [async] [unsafe] fn NAME[G](params) -> Ret where ...` plus a body.
    ///
    /// The declaration node is created right after the name, then the children
    /// are pushed in the reference dump order: `generic.N`, `param.N`, `where.N`,
    /// `body`. The return type spelling is scanned but its `ret` type node is
    /// P3 work. `text` carries the ABI string of an `extern "abi" fn` only.
    /// `[vis] [async] [unsafe] fn NAME[G](params) -> Ret where ... [body]`
    fn parse_function_decl(var self, item_start: Int, visibility: Int, is_async: Bool, is_unsafe: Bool, has_abi: Bool, abi: String, body_mode: Int) -> Int {
        let name_index: Int = self.state_pos
        if !self.expect_ident_bare(PARSER_ERR_FUNCTION_NAME, "expected function name") {
            let freed_abi: Int = free_string(abi)
            return 0 - 1
        }
        let name_start: Int = self.token_start_at(name_index)
        let name_end: Int = self.token_end_at(name_index)
        let name_text: String = self.token_text_at(name_index)
        let function_id: Int = self.make_node(AstNodeKind.Function, item_start, name_end)
        let set_name: Bool = self.node_set_name(function_id, name_text)
        let set_aux: Bool = self.node_set_aux_span(function_id, name_start, name_end)
        if visibility != 0 {
            let added_public: Bool = self.node_add_flag(function_id, ast_flag_public())
        }
        if is_async {
            let added_async: Bool = self.node_add_flag(function_id, ast_flag_async())
        }
        if is_unsafe {
            let added_unsafe: Bool = self.node_add_flag(function_id, ast_flag_unsafe())
        }
        if has_abi {
            let set_text: Bool = self.node_set_text(function_id, abi)
        }
        let freed_abi: Int = free_string(abi)
        if !self.parse_generic_params(function_id) {
            return 0 - 1
        }
        if !self.at(TokenKind.LParen) {
            self.fail_expected(PARSER_ERR_PARAMS, "expected `(` after function name")
            return 0 - 1
        }
        if !self.parse_param_list(function_id) {
            return 0 - 1
        }
        if self.at(TokenKind.Arrow) {
            let consumed_arrow: Token = self.bump()
            let ret: Int = self.parse_type_node()
            if ret < 0 {
                return 0 - 1
            }
            let pushed_ret: Int = self.node_push_child(function_id, "ret", ret)
        }
        if !self.parse_where_clause(function_id) {
            return 0 - 1
        }
        if self.at(TokenKind.LBrace) {
            if body_mode == PARSER_BODY_FORBIDDEN {
                self.fail_expected(PARSER_ERR_BODY, "functions declared with an ABI cannot have a body")
                return 0 - 1
            }
            let body: Int = self.parse_block_node()
            if body < 0 {
                return 0 - 1
            }
            let pushed_body: Int = self.node_push_child(function_id, "body", body)
        } else if body_mode == PARSER_BODY_REQUIRED && !self.state_interface {
            self.fail_expected(PARSER_ERR_BODY, "expected `{` to start block")
            return 0 - 1
        } else if self.at(TokenKind.Semi) {
            let consumed_semi_body: Token = self.bump()
        }
        let set_span: Bool = self.node_set_span(function_id, item_start, self.previous_end())
        return function_id
    }

    fn parse_function_body(var self) -> Int {
        return self.parse_block_node()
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

    // ---- P3: type / pattern / statement node builders ---------------------

    /// Build the arena type tree for one type expression.
    fn parse_type_node(var self) -> Int {
        if !self.enter_nesting("type") {
            return 0 - 1
        }
        let result: Int = self.parse_type_inner_node()
        self.exit_nesting()
        return result
    }

    fn parse_type_inner_node(var self) -> Int {
        let type_start: Int = self.current_start()
        if self.eat(TokenKind.Star) {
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
            let pointer: Int = self.make_node(AstNodeKind.TypePointer, type_start, self.previous_end())
            if is_const {
                let flagged: Bool = self.node_add_flag(pointer, ast_flag_pointer_const())
            }
            let pushed: Int = self.node_push_child(pointer, "inner", inner)
            return pointer
        }
        if self.eat(TokenKind.LBracket) {
            let element: Int = self.parse_type_node()
            if element < 0 {
                return 0 - 1
            }
            if !self.expect(TokenKind.Semi, PARSER_ERR_EXPR, "expected `;` after array element type") {
                return 0 - 1
            }
            if !self.at(TokenKind.Int) && !self.at(TokenKind.Ident) {
                self.push_error_here(PARSER_ERR_EXPR, "expected array length literal or generic length after `;`")
                return 0 - 1
            }
            let length_index: Int = self.state_pos
            let length_start: Int = self.token_start_at(length_index)
            let length_end: Int = self.token_end_at(length_index)
            let length_text: String = self.token_text_at(length_index)
            let is_int: Bool = self.at(TokenKind.Int)
            if is_int && !usize_literal_valid(length_text) {
                self.push_error_span(length_start, length_end, PARSER_ERR_EXPR, "array length literal must fit in `usize`")
                return 0 - 1
            }
            let consumed_len: Token = self.bump()
            if !self.expect(TokenKind.RBracket, PARSER_ERR_EXPR, "expected `]` after array type") {
                return 0 - 1
            }
            let array_type: Int = self.make_node(AstNodeKind.TypeArray, type_start, self.previous_end())
            let set_len: Bool = self.node_set_text(array_type, length_text)
            let pushed_element: Int = self.node_push_child(array_type, "element", element)
            return array_type
        }
        if self.eat(TokenKind.LParen) {
            let callable: Int = self.make_node(AstNodeKind.TypeCallable, type_start, type_start)
            var param_index: Int = 0
            var saw_comma: Bool = false
            while !self.at(TokenKind.RParen) && !self.at_eof() {
                let param_type: Int = self.parse_type_node()
                if param_type < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("param.", param_index)
                let pushed_param: Int = self.node_push_child(callable, label, param_type)
                param_index = param_index + 1
                if self.eat(TokenKind.Comma) {
                    saw_comma = true
                } else {
                    break
                }
            }
            if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, "expected `)` after type list") {
                return 0 - 1
            }
            if self.eat(TokenKind.Arrow) {
                let ret: Int = self.parse_type_node()
                if ret < 0 {
                    return 0 - 1
                }
                let pushed_ret: Int = self.node_push_child(callable, "ret", ret)
                let set_callable_span: Bool = self.node_set_span(callable, type_start, self.previous_end())
                return callable
            }
            if param_index == 1 && !saw_comma {
                let arena: *mut U8 = self.state_arena
                return ast_arena_node_child_at(arena, callable, 0)
            }
            let tuple_type: Int = self.make_node(AstNodeKind.TypeTuple, type_start, self.previous_end())
            let arena_tuple: *mut U8 = self.state_arena
            var item_index: Int = 0
            while item_index < param_index {
                let item_id: Int = ast_arena_node_child_at(arena_tuple, callable, item_index)
                let label: String = self.index_label("item.", item_index)
                let pushed_item: Int = self.node_push_child(tuple_type, label, item_id)
                item_index = item_index + 1
            }
            return tuple_type
        }
        let path: Int = self.parse_path()
        if path < 0 {
            return 0 - 1
        }
        let named: Int = self.make_node(AstNodeKind.TypeNamed, type_start, type_start)
        let pushed_path: Int = self.node_push_child(named, "path", path)
        if self.eat(TokenKind.LBracket) {
            var arg_index: Int = 0
            while !self.at(TokenKind.RBracket) && !self.at_eof() {
                let arg: Int = self.parse_type_node()
                if arg < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("arg.", arg_index)
                let pushed_arg: Int = self.node_push_child(named, label, arg)
                arg_index = arg_index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBracket, PARSER_ERR_EXPR, "expected `]` after generic arguments") {
                return 0 - 1
            }
        }
        let set_named_span: Bool = self.node_set_span(named, type_start, self.previous_end())
        return named
    }

    /// Build the arena pattern tree for one pattern.
    fn parse_pattern_node(var self) -> Int {
        if !self.enter_nesting("pattern") {
            return 0 - 1
        }
        let result: Int = self.parse_or_pattern_node()
        self.exit_nesting()
        return result
    }

    fn parse_or_pattern_node(var self) -> Int {
        let first: Int = self.parse_pattern_inner_node()
        if first < 0 {
            return 0 - 1
        }
        if !self.eat(TokenKind.Pipe) {
            return first
        }
        let arena: *mut U8 = self.state_arena
        let start: Int = ast_arena_node_span_start(arena, first)
        let node: Int = self.make_node(AstNodeKind.PatternOr, start, start)
        let pushed_first: Int = self.node_push_child(node, "item.0", first)
        var index: Int = 1
        var running: Bool = true
        while running {
            let alternative: Int = self.parse_pattern_inner_node()
            if alternative < 0 {
                return 0 - 1
            }
            let label: String = self.index_label("item.", index)
            let pushed: Int = self.node_push_child(node, label, alternative)
            index = index + 1
            if !self.eat(TokenKind.Pipe) {
                running = false
            }
        }
        let set_span: Bool = self.node_set_span(node, start, self.previous_end())
        return node
    }

    fn parse_pattern_inner_node(var self) -> Int {
        let pattern_start: Int = self.current_start()
        if self.at(TokenKind.Int) {
            let token_index: Int = self.state_pos
            let token_text: String = self.token_text_at(token_index)
            let token_end: Int = self.token_end_at(token_index)
            let consumed_int: Token = self.bump()
            if self.eat(TokenKind.DotDot) {
                var end_text: String = empty_string()
                if self.at(TokenKind.Int) {
                    let end_index: Int = self.state_pos
                    let end_value: String = self.token_text_at(end_index)
                    let consumed_end: Token = self.bump()
                    end_text = end_value
                }
                let range: Int = self.make_node(AstNodeKind.PatternRange, pattern_start, self.previous_end())
                let set_start: Bool = self.node_set_name(range, token_text)
                let set_end: Bool = self.node_set_text(range, end_text)
                return range
            }
            let integer: Int = self.make_node(AstNodeKind.PatternInteger, pattern_start, token_end)
            let set_text: Bool = self.node_set_text(integer, token_text)
            return integer
        }
        if self.at(TokenKind.DotDot) {
            let consumed_dots: Token = self.bump()
            if !self.at(TokenKind.Int) {
                self.push_error_here(PARSER_ERR_PATTERN, "expected integer after `..` in range pattern")
                return 0 - 1
            }
            let end_index: Int = self.state_pos
            let end_text: String = self.token_text_at(end_index)
            let consumed_end: Token = self.bump()
            let range: Int = self.make_node(AstNodeKind.PatternRange, pattern_start, self.previous_end())
            let set_end: Bool = self.node_set_text(range, end_text)
            return range
        }
        if self.at(TokenKind.String) {
            let text_index: Int = self.state_pos
            let text: String = self.token_text_at(text_index)
            let consumed_string: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.PatternString, pattern_start, self.previous_end())
            let set_text: Bool = self.node_set_text(node, text)
            return node
        }
        if self.at(TokenKind.TrueKw) {
            let consumed_true: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.PatternBool, pattern_start, self.previous_end())
            let flagged: Bool = self.node_add_flag(node, ast_flag_bool_value())
            return node
        }
        if self.at(TokenKind.FalseKw) {
            let consumed_false: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.PatternBool, pattern_start, self.previous_end())
            return node
        }
        if self.at(TokenKind.NoneKw) {
            let consumed_none: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.PatternNone, pattern_start, self.previous_end())
            return node
        }
        if self.eat(TokenKind.Underscore) {
            let node: Int = self.make_node(AstNodeKind.PatternWildcard, pattern_start, self.previous_end())
            return node
        }
        if self.eat(TokenKind.LParen) {
            let node: Int = self.make_node(AstNodeKind.PatternTuple, pattern_start, pattern_start)
            var index: Int = 0
            while !self.at(TokenKind.RParen) && !self.at_eof() {
                let item: Int = self.parse_pattern_node()
                if item < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("item.", index)
                let pushed: Int = self.node_push_child(node, label, item)
                index = index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RParen, PARSER_ERR_PATTERN, "expected `)` after tuple pattern") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(node, pattern_start, self.previous_end())
            return node
        }
        if self.eat(TokenKind.LBracket) {
            let node: Int = self.make_node(AstNodeKind.PatternArray, pattern_start, pattern_start)
            var index: Int = 0
            while !self.at(TokenKind.RBracket) && !self.at_eof() {
                let item: Int = self.parse_pattern_node()
                if item < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("item.", index)
                let pushed: Int = self.node_push_child(node, label, item)
                index = index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBracket, PARSER_ERR_PATTERN, "expected `]` after array pattern") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(node, pattern_start, self.previous_end())
            return node
        }
        let path: Int = self.parse_path()
        if path < 0 {
            return 0 - 1
        }
        if self.eat(TokenKind.LParen) {
            let node: Int = self.make_node(AstNodeKind.PatternTupleStruct, pattern_start, pattern_start)
            let pushed_path: Int = self.node_push_child(node, "path", path)
            var index: Int = 0
            while !self.at(TokenKind.RParen) && !self.at_eof() {
                let item: Int = self.parse_pattern_node()
                if item < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("item.", index)
                let pushed: Int = self.node_push_child(node, label, item)
                index = index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RParen, PARSER_ERR_PATTERN, "expected `)` after tuple-struct pattern") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(node, pattern_start, self.previous_end())
            return node
        }
        if self.eat(TokenKind.LBrace) {
            let node: Int = self.make_node(AstNodeKind.PatternStruct, pattern_start, pattern_start)
            let pushed_path: Int = self.node_push_child(node, "path", path)
            var field_index: Int = 0
            while !self.at(TokenKind.RBrace) && !self.at_eof() {
                if self.eat(TokenKind.DotDot) {
                    let flagged: Bool = self.node_add_flag(node, ast_flag_rest())
                    let consumed_comma: Bool = self.eat(TokenKind.Comma)
                    break
                }
                let name_index: Int = self.state_pos
                if !self.expect_ident_bare(PARSER_ERR_PATTERN, "expected pattern field") {
                    return 0 - 1
                }
                let name_start: Int = self.token_start_at(name_index)
                let name_end: Int = self.token_end_at(name_index)
                let name_text: String = self.token_text_at(name_index)
                let field: Int = self.make_node(AstNodeKind.PatternField, name_start, name_end)
                let set_name: Bool = self.node_set_name(field, name_text)
                let set_aux: Bool = self.node_set_aux_span(field, name_start, name_end)
                let label: String = self.index_label("field.", field_index)
                let pushed_field: Int = self.node_push_child(node, label, field)
                field_index = field_index + 1
                if self.eat(TokenKind.Colon) {
                    let pattern: Int = self.parse_pattern_node()
                    if pattern < 0 {
                        return 0 - 1
                    }
                    let pushed_pattern: Int = self.node_push_child(field, "pattern", pattern)
                }
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBrace, PARSER_ERR_PATTERN, "expected `}` after struct pattern") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(node, pattern_start, self.previous_end())
            return node
        }
        let arena: *mut U8 = self.state_arena
        let segment_count: Int = ast_arena_node_child_count(arena, path)
        if segment_count == 1 {
            let segment: Int = ast_arena_node_child_at(arena, path, 0)
            let segment_text: String = ast_arena_node_text(arena, segment)
            if is_binding_name_text(segment_text) {
                let path_start: Int = ast_arena_node_span_start(arena, path)
                let path_end: Int = ast_arena_node_span_end(arena, path)
                let node: Int = self.make_node(AstNodeKind.PatternName, path_start, path_end)
                let set_name: Bool = self.node_set_name(node, segment_text)
                return node
            }
            let freed_text: Int = free_string(segment_text)
        }
        let node: Int = self.make_node(AstNodeKind.PatternPath, pattern_start, self.previous_end())
        let pushed_path: Int = self.node_push_child(node, "path", path)
        return node
    }

    // ---- statements -------------------------------------------------------

    fn parse_block_node(var self) -> Int {
        if !self.enter_nesting("block") {
            return 0 - 1
        }
        let result: Int = self.parse_block_inner_node()
        self.exit_nesting()
        return result
    }

    fn parse_block_inner_node(var self) -> Int {
        let block_start: Int = self.current_start()
        if !self.expect(TokenKind.LBrace, PARSER_ERR_EXPR, "expected `{` to start block") {
            return 0 - 1
        }
        let block: Int = self.make_node(AstNodeKind.Block, block_start, block_start)
        var stmt_index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let before: Int = self.state_pos
            let outcome: Int = self.parse_statement_node(block, stmt_index)
            if outcome == 0 - 10 {
                let recovered: Bool = self.recover_statement(before)
                if self.state_pos == before {
                    let consumed_guard: Token = self.bump()
                }
            } else if outcome == 1 {
                break
            } else {
                stmt_index = stmt_index + 1
            }
        }
        let set_span: Bool = self.node_set_span(block, block_start, self.previous_end())
        if !self.expect(TokenKind.RBrace, PARSER_ERR_EXPR, "expected `}` after block") {
            return 0 - 1
        }
        let final_span: Bool = self.node_set_span(block, block_start, self.previous_end())
        return block
    }

    /// 0 = statement added, 1 = tail expression added, -10 = error.
    fn parse_statement_node(var self, block: Int, index: Int) -> Int {
        if self.at(TokenKind.Let) || self.at(TokenKind.Var) {
            let stmt_start: Int = self.current_start()
            let mutable: Bool = self.eat(TokenKind.Var)
            if !mutable {
                if !self.expect(TokenKind.Let, PARSER_ERR_STMT, "expected `let` or `var`") {
                    return 0 - 10
                }
            }
            let pattern: Int = self.parse_pattern_node()
            if pattern < 0 {
                return 0 - 10
            }
            var has_ty: Bool = false
            var ty: Int = 0
            if self.eat(TokenKind.Colon) {
                ty = self.parse_type_node()
                if ty < 0 {
                    return 0 - 10
                }
                has_ty = true
            }
            if !self.expect(TokenKind.Eq, PARSER_ERR_STMT, "expected `=` after pattern") {
                return 0 - 10
            }
            let value: Int = self.parse_expr_node()
            if value < 0 {
                return 0 - 10
            }
            let consumed_semi: Bool = self.eat(TokenKind.Semi)
            let node: Int = self.make_node(AstNodeKind.StmtLet, stmt_start, self.previous_end())
            if mutable {
                let flagged: Bool = self.node_add_flag(node, ast_flag_mutable())
            }
            let pushed_pattern: Int = self.node_push_child(node, "pattern", pattern)
            if has_ty {
                let pushed_ty: Int = self.node_push_child(node, "ty", ty)
            }
            let pushed_value: Int = self.node_push_child(node, "value", value)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.Return) {
            let stmt_start: Int = self.current_start()
            let consumed_return: Token = self.bump()
            var has_value: Bool = false
            var value: Int = 0
            if self.can_start_expr_node() {
                value = self.parse_expr_node()
                if value < 0 {
                    return 0 - 10
                }
                has_value = true
            }
            let consumed_semi: Bool = self.eat(TokenKind.Semi)
            let node: Int = self.make_node(AstNodeKind.StmtReturn, stmt_start, self.previous_end())
            if has_value {
                let pushed: Int = self.node_push_child(node, "value", value)
            }
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.Defer) {
            let stmt_start: Int = self.current_start()
            let consumed_defer: Token = self.bump()
            let expr: Int = self.parse_expr_node()
            if expr < 0 {
                return 0 - 10
            }
            if !self.expect(TokenKind.Semi, PARSER_ERR_STMT, "expected `;` after `defer`") {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtDefer, stmt_start, self.previous_end())
            let pushed: Int = self.node_push_child(node, "expr", expr)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.Break) {
            let stmt_start: Int = self.current_start()
            let consumed_break: Token = self.bump()
            if !self.expect(TokenKind.Semi, PARSER_ERR_STMT, "expected `;` after `break`") {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtBreak, stmt_start, self.previous_end())
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.Continue) {
            let stmt_start: Int = self.current_start()
            let consumed_continue: Token = self.bump()
            if !self.expect(TokenKind.Semi, PARSER_ERR_STMT, "expected `;` after `continue`") {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtContinue, stmt_start, self.previous_end())
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.While) {
            let stmt_start: Int = self.current_start()
            let consumed_while: Token = self.bump()
            let condition: Int = self.parse_head_expr_node()
            if condition < 0 {
                return 0 - 10
            }
            let body: Int = self.parse_block_node()
            if body < 0 {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtWhile, stmt_start, self.previous_end())
            let pushed_condition: Int = self.node_push_child(node, "condition", condition)
            let pushed_body: Int = self.node_push_child(node, "body", body)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.Loop) {
            let stmt_start: Int = self.current_start()
            let consumed_loop: Token = self.bump()
            let body: Int = self.parse_block_node()
            if body < 0 {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtLoop, stmt_start, self.previous_end())
            let pushed_body: Int = self.node_push_child(node, "body", body)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.For) {
            let stmt_start: Int = self.current_start()
            let consumed_for: Token = self.bump()
            if self.at(TokenKind.LegacyAwait) {
                let error_start: Int = self.current_start()
                let error_end: Int = self.current_end()
                let consumed_await: Token = self.bump()
                self.push_error_span(error_start, error_end, PARSER_ERR_STMT, "`for await` was removed from the language: iterate the container directly and call `task.join()` inside the loop body")
            }
            let pattern: Int = self.parse_pattern_node()
            if pattern < 0 {
                return 0 - 10
            }
            if !self.expect(TokenKind.In, PARSER_ERR_STMT, "expected `in` in `for` loop") {
                return 0 - 10
            }
            let iterable: Int = self.parse_head_expr_node()
            if iterable < 0 {
                return 0 - 10
            }
            let body: Int = self.parse_block_node()
            if body < 0 {
                return 0 - 10
            }
            let node: Int = self.make_node(AstNodeKind.StmtFor, stmt_start, self.previous_end())
            let pushed_pattern: Int = self.node_push_child(node, "pattern", pattern)
            let pushed_iterable: Int = self.node_push_child(node, "iterable", iterable)
            let pushed_body: Int = self.node_push_child(node, "body", body)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        let stmt_start: Int = self.current_start()
        let expr: Int = self.parse_expr_node()
        if expr < 0 {
            return 0 - 10
        }
        if self.eat(TokenKind.Semi) {
            let node: Int = self.make_node(AstNodeKind.StmtExpr, stmt_start, self.previous_end())
            let flagged: Bool = self.node_add_flag(node, ast_flag_terminated())
            let pushed: Int = self.node_push_child(node, "expr", expr)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        if self.at(TokenKind.RBrace) {
            let pushed_tail: Int = self.node_push_child(block, "tail", expr)
            return 1
        }
        if self.block_shaped_node(expr) || self.starts_statement() {
            let node: Int = self.make_node(AstNodeKind.StmtExpr, stmt_start, self.previous_end())
            let pushed: Int = self.node_push_child(node, "expr", expr)
            let label: String = self.index_label("stmt.", index)
            let pushed_node: Int = self.node_push_child(block, label, node)
            return 0
        }
        self.push_error_here(PARSER_ERR_STMT, "expected `;` or end of block")
        self.guard_cascade_here()
        let node: Int = self.make_node(AstNodeKind.StmtExpr, stmt_start, self.previous_end())
        let pushed: Int = self.node_push_child(node, "expr", expr)
        let label: String = self.index_label("stmt.", index)
        let pushed_node: Int = self.node_push_child(block, label, node)
        return 0
    }

    /// Skip one malformed statement so block parsing can resume.
    fn recover_statement(var self, statement_start: Int) -> Bool {
        if self.state_pos == statement_start {
            let consumed: Token = self.bump()
        }
        var depth: Int = 0
        while !self.at_eof() {
            let kind: TokenKind = self.peek_kind()
            if depth == 0 {
                if kind == TokenKind.Semi {
                    let consumed: Token = self.bump()
                    return true
                }
                if kind == TokenKind.RBrace {
                    return true
                }
                if self.at_statement_start() {
                    return true
                }
            }
            if kind == TokenKind.LBrace || kind == TokenKind.LParen || kind == TokenKind.LBracket {
                depth = depth + 1
            } else if kind == TokenKind.RBrace || kind == TokenKind.RParen || kind == TokenKind.RBracket {
                if depth > 0 {
                    depth = depth - 1
                }
            }
            let skipped: Token = self.bump()
        }
        return false
    }

    /// `is_statement_start` on the current token, with `{` treated as a start.
    fn at_statement_start(&self) -> Bool {
        let kind: TokenKind = self.peek_kind()
        if is_statement_start_kind(kind) {
            return true
        }
        return kind == TokenKind.LBrace
    }

    fn block_shaped_node(&self, id: Int) -> Bool {
        let arena: *mut U8 = self.state_arena
        let kind: String = ast_arena_node_kind_name(arena, id)
        var matched: Bool = false
        if kind == "ExprBlock" || kind == "ExprUnsafe" || kind == "ExprScope" || kind == "ExprIf" || kind == "ExprMatch" {
            matched = true
        }
        let freed: Int = free_string(kind)
        return matched
    }

    fn starts_statement(&self) -> Bool {
        let kind: TokenKind = self.peek_kind()
        if kind == TokenKind.Ident || kind == TokenKind.SelfKw {
            return self.starts_assignment() || self.starts_call_or_index()
        }
        return self.at_statement_start()
    }

    fn starts_assignment(&self) -> Bool {
        var offset: Int = 1
        var running: Bool = true
        var matched: Bool = false
        while running {
            let kind: TokenKind = self.nth_kind(offset)
            if kind == TokenKind.Dot {
                let next_kind: TokenKind = self.nth_kind(offset + 1)
                if next_kind == TokenKind.Ident || next_kind == TokenKind.SelfKw {
                    offset = offset + 2
                } else {
                    running = false
                }
            } else if kind == TokenKind.LBracket {
                var depth: Int = 0
                var scanning: Bool = true
                while scanning {
                    let inner: TokenKind = self.nth_kind(offset)
                    if inner == TokenKind.LBracket {
                        depth = depth + 1
                    } else if inner == TokenKind.RBracket {
                        if depth == 0 {
                            running = false
                            scanning = false
                        } else {
                            depth = depth - 1
                            if depth == 0 {
                                scanning = false
                            }
                        }
                    } else if inner == TokenKind.Eof {
                        running = false
                        scanning = false
                    }
                    if scanning {
                        offset = offset + 1
                    }
                }
                if running {
                    offset = offset + 1
                }
            } else if kind == TokenKind.Eq {
                matched = true
                running = false
            } else {
                running = false
            }
        }
        return matched
    }

    fn starts_call_or_index(&self) -> Bool {
        var offset: Int = 1
        var running: Bool = true
        var matched: Bool = false
        while running {
            let kind: TokenKind = self.nth_kind(offset)
            if kind == TokenKind.LParen || kind == TokenKind.LBracket {
                matched = true
                running = false
            } else if kind == TokenKind.Dot {
                let next_kind: TokenKind = self.nth_kind(offset + 1)
                if next_kind == TokenKind.Ident || next_kind == TokenKind.SelfKw {
                    offset = offset + 2
                } else {
                    running = false
                }
            } else {
                running = false
            }
        }
        return matched
    }

    fn can_start_expr_node(&self) -> Bool {
        let kind: TokenKind = self.peek_kind()
        return can_start_expr_kind(kind)
    }

    // ---- P3: expression node builders -------------------------------------

    /// Build the arena expression tree for one expression (struct literals allowed).
    fn parse_expr_node(var self) -> Int {
        if !self.enter_nesting("expression") {
            return 0 - 1
        }
        let result: Int = self.parse_expr_mode_node(PARSER_EXPR_ALLOW)
        self.exit_nesting()
        return result
    }

    /// Build the arena expression tree with head-position struct-literal rules.
    fn parse_head_expr_node(var self) -> Int {
        if !self.enter_nesting("expression") {
            return 0 - 1
        }
        let result: Int = self.parse_expr_mode_node(PARSER_EXPR_HEAD)
        self.exit_nesting()
        return result
    }

    fn parse_expr_mode_node(var self, mode: Int) -> Int {
        if self.at(TokenKind.If) {
            return self.parse_if_node(mode)
        }
        if self.at(TokenKind.Match) {
            return self.parse_match_node(mode)
        }
        return self.parse_binary_node(0, mode)
    }

    fn parse_if_node(var self, mode: Int) -> Int {
        let start: Int = self.current_start()
        if !self.expect(TokenKind.If, PARSER_ERR_EXPR, "expected `if`") {
            return 0 - 1
        }
        let condition: Int = self.parse_head_expr_node()
        if condition < 0 {
            return 0 - 1
        }
        let then_branch: Int = self.parse_block_node()
        if then_branch < 0 {
            return 0 - 1
        }
        var has_else: Bool = false
        var else_branch: Int = 0
        if self.eat(TokenKind.Else) {
            if self.at(TokenKind.If) {
                if !self.enter_nesting("`else if` chain") {
                    return 0 - 1
                }
                let nested: Int = self.parse_if_node(mode)
                self.exit_nesting()
                if nested < 0 {
                    return 0 - 1
                }
                has_else = true
                else_branch = nested
            } else if self.at(TokenKind.LBrace) {
                let block: Int = self.parse_block_node()
                if block < 0 {
                    return 0 - 1
                }
                let arena: *mut U8 = self.state_arena
                let block_start: Int = ast_arena_node_span_start(arena, block)
                let block_end: Int = ast_arena_node_span_end(arena, block)
                let wrapper: Int = self.make_node(AstNodeKind.ExprBlock, block_start, block_end)
                let pushed_block: Int = self.node_push_child(wrapper, "block", block)
                has_else = true
                else_branch = wrapper
            } else {
                self.push_error_here(PARSER_ERR_EXPR, "expected `if` or block after `else`")
                return 0 - 1
            }
        }
        let node: Int = self.make_node(AstNodeKind.ExprIf, start, self.previous_end())
        let pushed_condition: Int = self.node_push_child(node, "condition", condition)
        let pushed_then: Int = self.node_push_child(node, "then", then_branch)
        if has_else {
            let pushed_else: Int = self.node_push_child(node, "else", else_branch)
        }
        return node
    }

    fn parse_match_node(var self, mode: Int) -> Int {
        let start: Int = self.current_start()
        if !self.expect(TokenKind.Match, PARSER_ERR_EXPR, "expected `match`") {
            return 0 - 1
        }
        let value: Int = self.parse_head_expr_node()
        if value < 0 {
            return 0 - 1
        }
        if !self.expect(TokenKind.LBrace, PARSER_ERR_EXPR, "expected `{` after match value") {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ExprMatch, start, start)
        let pushed_value: Int = self.node_push_child(node, "value", value)
        var arm_index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let pattern: Int = self.parse_pattern_node()
            if pattern < 0 {
                return 0 - 1
            }
            let arena: *mut U8 = self.state_arena
            let arm_start: Int = ast_arena_node_span_start(arena, pattern)
            let arm_end: Int = ast_arena_node_span_end(arena, pattern)
            let arm: Int = self.make_node(AstNodeKind.MatchArm, arm_start, arm_end)
            let pushed_pattern: Int = self.node_push_child(arm, "pattern", pattern)
            if self.eat(TokenKind.If) {
                let guard: Int = self.parse_expr_node()
                if guard < 0 {
                    return 0 - 1
                }
                let pushed_guard: Int = self.node_push_child(arm, "guard", guard)
            }
            if !self.expect(TokenKind.FatArrow, PARSER_ERR_EXPR, "expected `=>` in match arm") {
                return 0 - 1
            }
            if self.at(TokenKind.LBrace) {
                let block: Int = self.parse_block_node()
                if block < 0 {
                    return 0 - 1
                }
                let block_start: Int = ast_arena_node_span_start(arena, block)
                let block_end: Int = ast_arena_node_span_end(arena, block)
                let wrapper: Int = self.make_node(AstNodeKind.ExprBlock, block_start, block_end)
                let pushed_block: Int = self.node_push_child(wrapper, "block", block)
                let pushed_body: Int = self.node_push_child(arm, "body", wrapper)
            } else {
                let body: Int = self.parse_expr_node()
                if body < 0 {
                    return 0 - 1
                }
                let pushed_body: Int = self.node_push_child(arm, "body", body)
            }
            let label: String = self.index_label("arm.", arm_index)
            let pushed_arm: Int = self.node_push_child(node, label, arm)
            arm_index = arm_index + 1
            let consumed_comma: Bool = self.eat(TokenKind.Comma)
        }
        if !self.expect(TokenKind.RBrace, PARSER_ERR_EXPR, "expected `}` after match arms") {
            return 0 - 1
        }
        let set_span: Bool = self.node_set_span(node, start, self.previous_end())
        return node
    }

    fn parse_binary_node(var self, min_prec: Int, mode: Int) -> Int {
        var left: Int = self.parse_prefix_node(mode)
        if left < 0 {
            return 0 - 1
        }
        let arena: *mut U8 = self.state_arena
        var running: Bool = true
        while running {
            let kind: TokenKind = self.peek_kind()
            let prec: Int = binary_precedence(kind)
            if prec == 0 || prec < min_prec {
                running = false
            } else {
                let code: Int = binary_code(kind)
                let consumed_op: Token = self.bump()
                let left_start: Int = ast_arena_node_span_start(arena, left)
                var next_min: Int = prec + 1
                if is_right_assoc_binary(kind) {
                    next_min = prec
                }
                if !self.enter_nesting("binary expression") {
                    return 0 - 1
                }
                let right: Int = self.parse_binary_node(next_min, mode)
                self.exit_nesting()
                if right < 0 {
                    return 0 - 1
                }
                let right_end: Int = ast_arena_node_span_end(arena, right)
                let node: Int = self.make_node(AstNodeKind.ExprBinary, left_start, right_end)
                let set_detail: Bool = self.node_set_detail(node, code)
                let pushed_left: Int = self.node_push_child(node, "left", left)
                let pushed_right: Int = self.node_push_child(node, "right", right)
                left = node
            }
        }
        return left
    }

    fn parse_prefix_node(var self, mode: Int) -> Int {
        if self.at(TokenKind.MoveKw) {
            return self.parse_closure_node()
        }
        if self.at(TokenKind.Ident) && self.word_at(self.state_pos, "go") {
            return self.parse_go_node(mode)
        }
        if self.at(TokenKind.Ident) && self.word_at(self.state_pos, "scope") && self.nth_kind(1) == TokenKind.LBrace {
            return self.parse_scope_node()
        }
        let unary: Int = unary_code(self.peek_kind())
        if unary != 0 {
            let start: Int = self.current_start()
            let consumed_op: Token = self.bump()
            let operand: Int = self.parse_nested_prefix_node(mode)
            if operand < 0 {
                return 0 - 1
            }
            let node: Int = self.make_node(AstNodeKind.ExprUnary, start, self.previous_end())
            let set_detail: Bool = self.node_set_detail(node, unary)
            let pushed: Int = self.node_push_child(node, "expr", operand)
            return node
        }
        if self.at(TokenKind.Unsafe) {
            let start: Int = self.current_start()
            let consumed_unsafe: Token = self.bump()
            let block: Int = self.parse_block_node()
            if block < 0 {
                return 0 - 1
            }
            let node: Int = self.make_node(AstNodeKind.ExprUnsafe, start, self.previous_end())
            let pushed: Int = self.node_push_child(node, "block", block)
            return node
        }
        if self.at(TokenKind.LegacyAwait) {
            let error_start: Int = self.current_start()
            let error_end: Int = self.current_end()
            let consumed_await: Token = self.bump()
            let operand: Int = self.parse_nested_prefix_node(mode)
            if operand < 0 {
                return 0 - 1
            }
            self.push_error_span(error_start, error_end, PARSER_ERR_EXPR, "`await` was removed from the language: call `task.join()` on the task handle instead")
            return operand
        }
        if self.at(TokenKind.LegacySpawn) {
            let error_start: Int = self.current_start()
            let error_end: Int = self.current_end()
            let consumed_spawn: Token = self.bump()
            let operand: Int = self.parse_nested_prefix_node(mode)
            if operand < 0 {
                return 0 - 1
            }
            self.push_error_span(error_start, error_end, PARSER_ERR_EXPR, "`spawn` was removed from the language: write `go f(args)` to start a fiber task")
            return operand
        }
        if self.at(TokenKind.LParen) {
            return self.parse_paren_or_closure_node(mode)
        }
        return self.parse_postfix_node(mode)
    }

    fn parse_nested_prefix_node(var self, mode: Int) -> Int {
        if !self.enter_nesting("prefix expression") {
            return 0 - 1
        }
        let result: Int = self.parse_prefix_node(mode)
        self.exit_nesting()
        return result
    }

    fn parse_go_node(var self, mode: Int) -> Int {
        let start: Int = self.current_start()
        let consumed_go: Token = self.bump()
        if !self.enter_nesting("`go` expression") {
            return 0 - 1
        }
        let operand: Int = self.parse_expr_mode_node(mode)
        self.exit_nesting()
        if operand < 0 {
            return 0 - 1
        }
        let arena: *mut U8 = self.state_arena
        let kind: String = ast_arena_node_kind_name(arena, operand)
        var is_call: Bool = false
        if kind == "ExprCall" {
            is_call = true
        }
        let freed_kind: Int = free_string(kind)
        if !is_call {
            let error_start: Int = ast_arena_node_span_start(arena, operand)
            let error_end: Int = ast_arena_node_span_end(arena, operand)
            self.push_error_span(error_start, error_end, PARSER_ERR_EXPR, "`go` expects a function call as its operand")
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ExprGo, start, self.previous_end())
        let pushed: Int = self.node_push_child(node, "expr", operand)
        return node
    }

    fn parse_scope_node(var self) -> Int {
        let start: Int = self.current_start()
        let consumed_scope: Token = self.bump()
        let block: Int = self.parse_block_node()
        if block < 0 {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ExprScope, start, self.previous_end())
        let pushed: Int = self.node_push_child(node, "block", block)
        return node
    }

    fn parse_paren_or_closure_node(var self, mode: Int) -> Int {
        let mark: Int = self.push_mark()
        let closure: Int = self.parse_closure_node()
        if closure >= 0 {
            return closure
        }
        let reset: Bool = self.reset_to_mark(mark)
        return self.parse_postfix_node(mode)
    }

    fn parse_closure_node(var self) -> Int {
        let start: Int = self.current_start()
        let is_move: Bool = self.eat(TokenKind.MoveKw)
        if !self.expect(TokenKind.LParen, PARSER_ERR_EXPR, "expected `(` to start closure parameters") {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ExprClosure, start, start)
        if is_move {
            let flagged: Bool = self.node_add_flag(node, ast_flag_move_closure())
        }
        var param_index: Int = 0
        while !self.at(TokenKind.RParen) && !self.at_eof() {
            let name_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_EXPR, "expected closure parameter name") {
                return 0 - 1
            }
            let name_start: Int = self.token_start_at(name_index)
            let name_end: Int = self.token_end_at(name_index)
            let name_text: String = self.token_text_at(name_index)
            let param: Int = self.make_node(AstNodeKind.ClosureParam, name_start, name_end)
            let set_name: Bool = self.node_set_name(param, name_text)
            let set_aux: Bool = self.node_set_aux_span(param, name_start, name_end)
            if self.eat(TokenKind.Colon) {
                let ty: Int = self.parse_type_node()
                if ty < 0 {
                    return 0 - 1
                }
                let pushed_ty: Int = self.node_push_child(param, "ty", ty)
            }
            let label: String = self.index_label("param.", param_index)
            let pushed_param: Int = self.node_push_child(node, label, param)
            param_index = param_index + 1
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, "expected `)` after closure parameters") {
            return 0 - 1
        }
        if !self.expect(TokenKind.FatArrow, PARSER_ERR_EXPR, "expected `=>` after closure parameters") {
            return 0 - 1
        }
        if self.at(TokenKind.LBrace) {
            let block: Int = self.parse_block_node()
            if block < 0 {
                return 0 - 1
            }
            let arena: *mut U8 = self.state_arena
            let block_start: Int = ast_arena_node_span_start(arena, block)
            let block_end: Int = ast_arena_node_span_end(arena, block)
            let wrapper: Int = self.make_node(AstNodeKind.ExprBlock, block_start, block_end)
            let pushed_block: Int = self.node_push_child(wrapper, "block", block)
            let pushed_body: Int = self.node_push_child(node, "body", wrapper)
        } else {
            let body: Int = self.parse_expr_node()
            if body < 0 {
                return 0 - 1
            }
            let pushed_body: Int = self.node_push_child(node, "body", body)
        }
        let set_span: Bool = self.node_set_span(node, start, self.previous_end())
        return node
    }

    fn parse_postfix_node(var self, mode: Int) -> Int {
        var expr: Int = self.parse_primary_node()
        if expr < 0 {
            return 0 - 1
        }
        let arena: *mut U8 = self.state_arena
        var running: Bool = true
        while running {
            if self.at(TokenKind.LParen) {
                let start: Int = ast_arena_node_span_start(arena, expr)
                let consumed_open: Token = self.bump()
                let call: Int = self.make_node(AstNodeKind.ExprCall, start, start)
                let pushed_callee: Int = self.node_push_child(call, "callee", expr)
                var arg_index: Int = 0
                while !self.at(TokenKind.RParen) && !self.at_eof() {
                    if self.at(TokenKind.Ident) && self.nth_kind(1) == TokenKind.Colon {
                        let name_index: Int = self.state_pos
                        if !self.expect_ident_bare(PARSER_ERR_EXPR, "expected named argument label") {
                            return 0 - 1
                        }
                        let name_start: Int = self.token_start_at(name_index)
                        let name_end: Int = self.token_end_at(name_index)
                        let name_text: String = self.token_text_at(name_index)
                        if !self.expect(TokenKind.Colon, PARSER_ERR_EXPR, "expected `:` after named argument label") {
                            return 0 - 1
                        }
                        let value: Int = self.parse_expr_node()
                        if value < 0 {
                            return 0 - 1
                        }
                        let arg: Int = self.make_node(AstNodeKind.CallArgNamed, name_start, name_end)
                        let set_name: Bool = self.node_set_name(arg, name_text)
                        let set_aux: Bool = self.node_set_aux_span(arg, name_start, name_end)
                        let pushed_value: Int = self.node_push_child(arg, "value", value)
                        let label: String = self.index_label("arg.", arg_index)
                        let pushed_arg: Int = self.node_push_child(call, label, arg)
                    } else {
                        let value: Int = self.parse_expr_node()
                        if value < 0 {
                            return 0 - 1
                        }
                        let value_start: Int = ast_arena_node_span_start(arena, value)
                        let value_end: Int = ast_arena_node_span_end(arena, value)
                        let arg: Int = self.make_node(AstNodeKind.CallArgPositional, value_start, value_end)
                        let pushed_value: Int = self.node_push_child(arg, "value", value)
                        let label: String = self.index_label("arg.", arg_index)
                        let pushed_arg: Int = self.node_push_child(call, label, arg)
                    }
                    arg_index = arg_index + 1
                    if !self.eat(TokenKind.Comma) {
                        break
                    }
                }
                if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, "expected `)` after call arguments") {
                    return 0 - 1
                }
                let set_span: Bool = self.node_set_span(call, start, self.previous_end())
                expr = call
            } else if self.at(TokenKind.Dot) && self.nth_kind(1) == TokenKind.Ident {
                let start: Int = ast_arena_node_span_start(arena, expr)
                let consumed_dot: Token = self.bump()
                let field_index: Int = self.state_pos
                if !self.expect_ident_bare(PARSER_ERR_EXPR, "expected member name after `.`") {
                    return 0 - 1
                }
                let field_start: Int = self.token_start_at(field_index)
                let field_end: Int = self.token_end_at(field_index)
                let field_text: String = self.token_text_at(field_index)
                let node: Int = self.make_node(AstNodeKind.ExprMember, start, self.previous_end())
                let set_name: Bool = self.node_set_name(node, field_text)
                let set_aux: Bool = self.node_set_aux_span(node, field_start, field_end)
                let pushed_object: Int = self.node_push_child(node, "object", expr)
                expr = node
            } else if self.at(TokenKind.LBracket) {
                let start: Int = ast_arena_node_span_start(arena, expr)
                let consumed_open: Token = self.bump()
                let bracket: Int = self.make_node(AstNodeKind.ExprBracket, start, start)
                let pushed_target: Int = self.node_push_child(bracket, "target", expr)
                var item_index: Int = 0
                while !self.at(TokenKind.RBracket) && !self.at_eof() {
                    let item: Int = self.parse_expr_node()
                    if item < 0 {
                        return 0 - 1
                    }
                    let label: String = self.index_label("item.", item_index)
                    let pushed_item: Int = self.node_push_child(bracket, label, item)
                    item_index = item_index + 1
                    if !self.eat(TokenKind.Comma) {
                        break
                    }
                }
                if !self.expect(TokenKind.RBracket, PARSER_ERR_EXPR, "expected `]` after bracket expression") {
                    return 0 - 1
                }
                let set_span: Bool = self.node_set_span(bracket, start, self.previous_end())
                expr = bracket
            } else if self.at(TokenKind.Question) {
                let start: Int = ast_arena_node_span_start(arena, expr)
                let consumed_question: Token = self.bump()
                let node: Int = self.make_node(AstNodeKind.ExprQuestion, start, self.previous_end())
                let pushed: Int = self.node_push_child(node, "expr", expr)
                expr = node
            } else if self.at(TokenKind.As) {
                let start: Int = ast_arena_node_span_start(arena, expr)
                let consumed_as: Token = self.bump()
                let ty: Int = self.parse_type_node()
                if ty < 0 {
                    return 0 - 1
                }
                let ty_end: Int = ast_arena_node_span_end(arena, ty)
                let node: Int = self.make_node(AstNodeKind.ExprCast, start, ty_end)
                let pushed_expr: Int = self.node_push_child(node, "expr", expr)
                let pushed_ty: Int = self.node_push_child(node, "ty", ty)
                expr = node
            } else if self.at(TokenKind.LBrace) && self.looks_like_struct_literal_node() {
                let path: Int = self.expr_to_path_node(expr)
                if path < 0 {
                    running = false
                } else if mode == PARSER_EXPR_HEAD {
                    let built: Int = self.parse_struct_literal_tail_node(expr, path, true)
                    if built < 0 {
                        return 0 - 1
                    }
                    if built == 0 {
                        running = false
                    } else {
                        expr = built
                    }
                } else {
                    let built: Int = self.parse_struct_literal_tail_node(expr, path, false)
                    if built < 0 {
                        return 0 - 1
                    }
                    expr = built
                }
            } else {
                running = false
            }
        }
        return expr
    }

    fn parse_primary_node(var self) -> Int {
        let start: Int = self.current_start()
        if self.at(TokenKind.Ident) && self.nth_kind(1) == TokenKind.LParen {
            var builtin: String = empty_string()
            var is_align: Bool = false
            var matched_builtin: Bool = false
            if self.word_at(self.state_pos, "sizeof") {
                builtin = "sizeof"
                matched_builtin = true
            } else if self.word_at(self.state_pos, "alignof") {
                builtin = "alignof"
                is_align = true
                matched_builtin = true
            }
            if matched_builtin {
                return self.parse_sizeof_node(start, builtin, is_align)
            }
            let freed_builtin: Int = free_string(builtin)
        }
        if self.at(TokenKind.Ident) || self.at(TokenKind.SelfKw) {
            let token_index: Int = self.state_pos
            let token_start: Int = self.token_start_at(token_index)
            let token_end: Int = self.token_end_at(token_index)
            let token_text: String = self.token_text_at(token_index)
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprName, token_start, token_end)
            let set_name: Bool = self.node_set_name(node, token_text)
            return node
        }
        if self.at(TokenKind.Int) {
            let token_index: Int = self.state_pos
            let token_start: Int = self.token_start_at(token_index)
            let token_end: Int = self.token_end_at(token_index)
            let token_text: String = self.token_text_at(token_index)
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprInteger, token_start, token_end)
            let set_text: Bool = self.node_set_text(node, token_text)
            return node
        }
        if self.at(TokenKind.String) || self.at(TokenKind.FormatString) {
            let is_format: Bool = self.at(TokenKind.FormatString)
            let token_index: Int = self.state_pos
            let token_start: Int = self.token_start_at(token_index)
            let token_end: Int = self.token_end_at(token_index)
            let token_text: String = self.token_text_at(token_index)
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprString, token_start, token_end)
            let set_text: Bool = self.node_set_text(node, token_text)
            if is_format {
                let flagged: Bool = self.node_add_flag(node, ast_flag_format_string())
            }
            return node
        }
        if self.at(TokenKind.TrueKw) {
            let token_start: Int = self.current_start()
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprBool, token_start, self.previous_end())
            let flagged: Bool = self.node_add_flag(node, ast_flag_bool_value())
            return node
        }
        if self.at(TokenKind.FalseKw) {
            let token_start: Int = self.current_start()
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprBool, token_start, self.previous_end())
            return node
        }
        if self.at(TokenKind.NoneKw) {
            let token_start: Int = self.current_start()
            let consumed: Token = self.bump()
            let node: Int = self.make_node(AstNodeKind.ExprNone, token_start, self.previous_end())
            return node
        }
        if self.at(TokenKind.LBrace) {
            let block: Int = self.parse_block_node()
            if block < 0 {
                return 0 - 1
            }
            let arena: *mut U8 = self.state_arena
            let block_start: Int = ast_arena_node_span_start(arena, block)
            let block_end: Int = ast_arena_node_span_end(arena, block)
            let node: Int = self.make_node(AstNodeKind.ExprBlock, block_start, block_end)
            let pushed: Int = self.node_push_child(node, "block", block)
            return node
        }
        if self.at(TokenKind.LBracket) {
            let consumed_open: Token = self.bump()
            let array: Int = self.make_node(AstNodeKind.ExprArray, start, start)
            var item_index: Int = 0
            while !self.at(TokenKind.RBracket) && !self.at_eof() {
                let item: Int = self.parse_expr_node()
                if item < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("item.", item_index)
                let pushed_item: Int = self.node_push_child(array, label, item)
                item_index = item_index + 1
                if item_index == 1 && self.eat(TokenKind.Semi) {
                    if !self.at(TokenKind.Int) && !self.at(TokenKind.Ident) {
                        self.push_error_here(PARSER_ERR_EXPR, "expected array length literal or generic length after `;`")
                        return 0 - 1
                    }
                    let length_index: Int = self.state_pos
                    let length_start: Int = self.token_start_at(length_index)
                    let length_end: Int = self.token_end_at(length_index)
                    let length_text: String = self.token_text_at(length_index)
                    let is_int_len: Bool = self.at(TokenKind.Int)
                    if is_int_len && !usize_literal_valid(length_text) {
                        self.push_error_span(length_start, length_end, PARSER_ERR_EXPR, "array length literal must fit in `usize`")
                        return 0 - 1
                    }
                    let consumed_len: Token = self.bump()
                    if !self.expect(TokenKind.RBracket, PARSER_ERR_EXPR, "expected `]` after array literal") {
                        return 0 - 1
                    }
                    let repeat: Int = self.make_node(AstNodeKind.ExprRepeatArray, start, self.previous_end())
                    let set_len: Bool = self.node_set_text(repeat, length_text)
                    let set_len_span: Bool = self.node_set_aux_span(repeat, length_start, length_end)
                    let pushed_value: Int = self.node_push_child(repeat, "value", item)
                    return repeat
                }
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RBracket, PARSER_ERR_EXPR, "expected `]` after array literal") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(array, start, self.previous_end())
            return array
        }
        if self.at(TokenKind.LParen) {
            let consumed_open: Token = self.bump()
            if self.eat(TokenKind.RParen) {
                let tuple: Int = self.make_node(AstNodeKind.ExprTuple, start, self.previous_end())
                return tuple
            }
            let first: Int = self.parse_expr_node()
            if first < 0 {
                return 0 - 1
            }
            if !self.eat(TokenKind.Comma) {
                if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, "expected `)` after expression") {
                    return 0 - 1
                }
                return first
            }
            let tuple: Int = self.make_node(AstNodeKind.ExprTuple, start, start)
            let pushed_first: Int = self.node_push_child(tuple, "item.0", first)
            var item_index: Int = 1
            while !self.at(TokenKind.RParen) && !self.at_eof() {
                let item: Int = self.parse_expr_node()
                if item < 0 {
                    return 0 - 1
                }
                let label: String = self.index_label("item.", item_index)
                let pushed_item: Int = self.node_push_child(tuple, label, item)
                item_index = item_index + 1
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, "expected `)` after tuple literal") {
                return 0 - 1
            }
            let set_span: Bool = self.node_set_span(tuple, start, self.previous_end())
            return tuple
        }
        self.push_error_here(PARSER_ERR_EXPR, "expected expression")
        return 0 - 1
    }

    fn parse_sizeof_node(var self, start: Int, builtin: String, is_align: Bool) -> Int {
        let consumed_name: Token = self.bump()
        let consumed_open: Token = self.bump()
        let kind: TokenKind = self.peek_kind()
        let accepts_type: Bool = kind == TokenKind.Ident || kind == TokenKind.Star || kind == TokenKind.LBracket || kind == TokenKind.LParen
        if !accepts_type {
            var builder: Line = line_new()
            let wrote_open: Int = builder.text("`")
            let wrote_name: Int = builder.text(builtin)
            let wrote_tail: Int = builder.text("` takes a type, not a value")
            let message: String = builder.finish()
            self.push_error_here(PARSER_ERR_EXPR, message)
            return 0 - 1
        }
        let ty: Int = self.parse_type_node()
        if ty < 0 {
            return 0 - 1
        }
        var builder: Line = line_new()
        let wrote_prefix: Int = builder.text("expected `)` after the type in `")
        let wrote_name: Int = builder.text(builtin)
        let wrote_tail: Int = builder.text("`")
        let message: String = builder.finish()
        if !self.expect(TokenKind.RParen, PARSER_ERR_EXPR, message) {
            return 0 - 1
        }
        let node: Int = self.make_node(AstNodeKind.ExprSizeOf, start, self.previous_end())
        if is_align {
            let flagged: Bool = self.node_add_flag(node, ast_flag_is_align())
        }
        let pushed: Int = self.node_push_child(node, "ty", ty)
        return node
    }

    fn looks_like_struct_literal_node(&self) -> Bool {
        if !self.at(TokenKind.LBrace) {
            return false
        }
        let first: TokenKind = self.nth_kind(1)
        let second: TokenKind = self.nth_kind(2)
        if first == TokenKind.RBrace {
            return true
        }
        if first == TokenKind.Ident {
            return second == TokenKind.Colon || second == TokenKind.Comma || second == TokenKind.RBrace
        }
        return false
    }

    fn parse_struct_literal_fields_node(var self, parent: Int) -> Bool {
        var field_index: Int = 0
        while !self.at(TokenKind.RBrace) && !self.at_eof() {
            let name_index: Int = self.state_pos
            if !self.expect_ident_bare(PARSER_ERR_EXPR, "expected field name in struct literal") {
                return false
            }
            let name_start: Int = self.token_start_at(name_index)
            let name_end: Int = self.token_end_at(name_index)
            let name_text: String = self.token_text_at(name_index)
            let field: Int = self.make_node(AstNodeKind.StructLiteralField, name_start, name_end)
            let set_name: Bool = self.node_set_name(field, name_text)
            let set_aux: Bool = self.node_set_aux_span(field, name_start, name_end)
            let label: String = self.index_label("field.", field_index)
            let pushed_field: Int = self.node_push_child(parent, label, field)
            field_index = field_index + 1
            if self.eat(TokenKind.Colon) {
                let value: Int = self.parse_expr_node()
                if value < 0 {
                    return false
                }
                let pushed_value: Int = self.node_push_child(field, "value", value)
            }
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        return true
    }

    /// Parse `{ field: value, .. }` onto an existing place expression. Returns
    /// the struct-literal node, or 0 when a head-position speculation rolls back.
    fn parse_struct_literal_tail_node(var self, expr: Int, path: Int, speculative: Bool) -> Int {
        let mark: Int = self.push_mark()
        let arena: *mut U8 = self.state_arena
        let start: Int = ast_arena_node_span_start(arena, expr)
        let consumed_open: Token = self.bump()
        let node: Int = self.make_node(AstNodeKind.ExprStructLiteral, start, start)
        let pushed_path: Int = self.node_push_child(node, "path", path)
        var fields_ok: Bool = self.parse_struct_literal_fields_node(node)
        if !self.expect(TokenKind.RBrace, PARSER_ERR_EXPR, "expected `}` after struct literal") {
            return 0 - 1
        }
        if speculative && !self.at(TokenKind.Dot) && !self.at(TokenKind.LBracket) {
            let reset: Bool = self.reset_to_mark(mark)
            return 0
        }
        let set_span: Bool = self.node_set_span(node, start, self.previous_end())
        return node
    }

    fn expr_to_path_node(&self, expr: Int) -> Int {
        let arena: *mut U8 = self.state_arena
        let kind: String = ast_arena_node_kind_name(arena, expr)
        if kind == "ExprName" {
            let name: String = ast_arena_node_name(arena, expr)
            let start: Int = ast_arena_node_span_start(arena, expr)
            let end: Int = ast_arena_node_span_end(arena, expr)
            let path: Int = self.make_node(AstNodeKind.Path, start, end)
            let segment: Int = self.make_node(AstNodeKind.PathSegment, start, end)
            let set_text: Bool = self.node_set_text(segment, name)
            let set_aux: Bool = self.node_set_aux_span(segment, start, end)
            let pushed: Int = self.node_push_child(path, "segment.0", segment)
            let freed_kind: Int = free_string(kind)
            return path
        }
        if kind == "ExprMember" {
            let object: Int = ast_arena_node_child_at(arena, expr, 0)
            let base: Int = self.expr_to_path_node(object)
            let freed_kind: Int = free_string(kind)
            if base < 0 {
                return 0 - 1
            }
            let field: String = ast_arena_node_name(arena, expr)
            let field_start: Int = ast_arena_node_aux_span_start(arena, expr)
            let field_end: Int = ast_arena_node_aux_span_end(arena, expr)
            let segment: Int = self.make_node(AstNodeKind.PathSegment, field_start, field_end)
            let set_text: Bool = self.node_set_text(segment, field)
            let set_aux: Bool = self.node_set_aux_span(segment, field_start, field_end)
            let count: Int = ast_arena_node_child_count(arena, base)
            let label: String = self.index_label("segment.", count)
            let pushed: Int = self.node_push_child(base, label, segment)
            let start: Int = ast_arena_node_span_start(arena, base)
            let set_span: Bool = self.node_set_span(base, start, field_end)
            return base
        }
        let freed_kind: Int = free_string(kind)
        return 0 - 1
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

// ---- operator and statement tables ----------------------------------------
//
// These restate the reference parser's precedence table (`parser/expr.rs`), its
// operator AST codes (`ql_ast::BinaryOp` / `ql_ast::UnaryOp` order, which is
// also the dump spelling order in `ast.ql`) and the token sets statement
// recovery keys on (`parser/stmt.rs`).

fn is_right_assoc_binary(kind: TokenKind) -> Bool {
    return match kind {
        TokenKind.Eq => true,
        _ => false,
    }
}

fn binary_precedence(kind: TokenKind) -> Int {
    return match kind {
        TokenKind.Eq => 1,
        TokenKind.PipePipe => 2,
        TokenKind.AmpAmp => 3,
        TokenKind.EqEq => 4,
        TokenKind.BangEq => 4,
        TokenKind.Gt => 5,
        TokenKind.GtEq => 5,
        TokenKind.Lt => 5,
        TokenKind.LtEq => 5,
        TokenKind.Pipe => 6,
        TokenKind.Caret => 7,
        TokenKind.Amp => 8,
        TokenKind.Shl => 9,
        TokenKind.Shr => 9,
        TokenKind.Plus => 10,
        TokenKind.Minus => 10,
        TokenKind.Star => 11,
        TokenKind.Slash => 11,
        TokenKind.Percent => 11,
        _ => 0,
    }
}

fn binary_code(kind: TokenKind) -> Int {
    return match kind {
        TokenKind.Eq => 1,
        TokenKind.PipePipe => 2,
        TokenKind.AmpAmp => 3,
        TokenKind.Pipe => 4,
        TokenKind.Caret => 5,
        TokenKind.Amp => 6,
        TokenKind.Shl => 7,
        TokenKind.Shr => 8,
        TokenKind.Plus => 9,
        TokenKind.Minus => 10,
        TokenKind.Star => 11,
        TokenKind.Slash => 12,
        TokenKind.Percent => 13,
        TokenKind.EqEq => 14,
        TokenKind.BangEq => 15,
        TokenKind.Gt => 16,
        TokenKind.GtEq => 17,
        TokenKind.Lt => 18,
        TokenKind.LtEq => 19,
        _ => 0,
    }
}

fn unary_code(kind: TokenKind) -> Int {
    return match kind {
        TokenKind.Bang => 1,
        TokenKind.Tilde => 2,
        TokenKind.Minus => 3,
        TokenKind.Star => 6,
        TokenKind.Amp => 7,
        _ => 0,
    }
}

/// Token kinds that can begin an expression; block-shaped statements use the
/// same set to decide whether a `;`-less expression may start.
fn can_start_expr_kind(kind: TokenKind) -> Bool {
    return match kind {
        TokenKind.Ident => true,
        TokenKind.SelfKw => true,
        TokenKind.Int => true,
        TokenKind.String => true,
        TokenKind.FormatString => true,
        TokenKind.TrueKw => true,
        TokenKind.FalseKw => true,
        TokenKind.NoneKw => true,
        TokenKind.If => true,
        TokenKind.Match => true,
        TokenKind.LBrace => true,
        TokenKind.LBracket => true,
        TokenKind.LParen => true,
        TokenKind.Unsafe => true,
        TokenKind.MoveKw => true,
        TokenKind.LegacyAwait => true,
        TokenKind.LegacySpawn => true,
        TokenKind.Bang => true,
        TokenKind.Tilde => true,
        TokenKind.Minus => true,
        _ => false,
    }
}

/// Token kinds that begin a statement in a block; statement recovery stops in
/// front of one so the main loop resumes parsing there.
fn is_statement_start_kind(kind: TokenKind) -> Bool {
    return match kind {
        TokenKind.Let => true,
        TokenKind.Var => true,
        TokenKind.Return => true,
        TokenKind.Defer => true,
        TokenKind.Break => true,
        TokenKind.Continue => true,
        TokenKind.While => true,
        TokenKind.Loop => true,
        TokenKind.For => true,
        TokenKind.If => true,
        TokenKind.Match => true,
        TokenKind.Unsafe => true,
        _ => false,
    }
}
