package selfhost.frontend.ast

// DP2 frozen AST arena for the B1 self-hosted front end.
//
// The arena is the contract between the P1 parser (writer) and the P1 dump
// (reader): one flat slot array of `AstNode` values, one append-only edge pool
// for child links and one interned string pool for names, operators, text and
// child path labels. Node ids are stable `Int`s (append order); `0 - 1` means
// "absent".
//
// Layout invariants (frozen after A0):
//   - `AstNode` holds only scalars. Names/text/labels live in `AstArena.arena_strings`
//     as ids, so no slot owns a `String`/`Vec`; releasing the arena is a flat
//     walk of the three stores and can never double free.
//   - `node_start`/`node_end` are byte offsets into the source; `node_aux_start`/
//     `node_aux_end` are the second span some nodes need (name span, alias span,
//     len span, field span, decl span); `0 .. 0` means "no second span".
//   - `node_detail` is a kind-scoped code: binary operator code 1..19, unary
//     operator code 1..7 for `ExprUnary`, receiver code 1..5 for `ParamReceiver`,
//     `EnumVariant` field shape 1..3. `0` means "no detail".
//   - `node_flags` is the bit set below; bits not listed for a kind are `0`.
//   - Children are a singly linked edge list in insertion order, and the
//     insertion order must reproduce the reference dump's child order. The
//     `edge_label` is the structured child path segment (`path`, `ret`,
//     `generic.0`, `field.2`, ...), so the dump can emit `NODE path="..."`.
//
// The public package-root surface lives in `src/lib.ql` (`ast_*` wrappers). It
// hands out an opaque `*mut U8` handle (the address of a heap `AstArena`) so the
// private layout never crosses the package boundary and the test bridge only
// sees primitives; callers inside the package use the typed methods below.

use selfhost.frontend.span.Span as Span
use std.array.Vec as Vec
use std.memory.alloc_bytes as alloc_bytes
use std.memory.release_bytes as release_bytes
use std.io.free_string as free_string
use std.option.Option as Option
use std.string.String.{len, view}
use std.string.StringView as StringView
use std.string.StringView.{copy, order}

// ---- frozen node kind table (79 variants, reference dump order) -------------

/// Every node kind the reference AST produces, in the reference dump's order.
pub enum AstNodeKind {
    Package,
    Use,
    UseItem,
    Path,
    PathSegment,
    Function,
    ParamRegular,
    ParamReceiver,
    GenericParam,
    WherePredicate,
    Const,
    Static,
    Struct,
    Field,
    Enum,
    EnumVariant,
    Trait,
    Impl,
    Extend,
    TypeAlias,
    ExternBlock,
    TypePointer,
    TypeArray,
    TypeNamed,
    TypeTuple,
    TypeCallable,
    Block,
    StmtLet,
    StmtReturn,
    StmtDefer,
    StmtBreak,
    StmtContinue,
    StmtWhile,
    StmtLoop,
    StmtFor,
    StmtExpr,
    ExprName,
    ExprInteger,
    ExprString,
    ExprBool,
    ExprNone,
    ExprTuple,
    ExprArray,
    ExprRepeatArray,
    ExprBlock,
    ExprUnsafe,
    ExprGo,
    ExprScope,
    ExprIf,
    ExprMatch,
    ExprClosure,
    ExprCall,
    ExprMember,
    ExprBracket,
    ExprStructLiteral,
    ExprBinary,
    ExprUnary,
    ExprQuestion,
    ExprCast,
    ExprSizeOf,
    MatchArm,
    CallArgPositional,
    CallArgNamed,
    StructLiteralField,
    ClosureParam,
    PatternName,
    PatternOr,
    PatternTuple,
    PatternArray,
    PatternPath,
    PatternTupleStruct,
    PatternStruct,
    PatternInteger,
    PatternRange,
    PatternString,
    PatternBool,
    PatternNone,
    PatternWildcard,
    PatternField,
}

const KIND_COUNT: Int = 79

fn kind_order() -> [AstNodeKind; 79] {
    return [
        AstNodeKind.Package,
        AstNodeKind.Use,
        AstNodeKind.UseItem,
        AstNodeKind.Path,
        AstNodeKind.PathSegment,
        AstNodeKind.Function,
        AstNodeKind.ParamRegular,
        AstNodeKind.ParamReceiver,
        AstNodeKind.GenericParam,
        AstNodeKind.WherePredicate,
        AstNodeKind.Const,
        AstNodeKind.Static,
        AstNodeKind.Struct,
        AstNodeKind.Field,
        AstNodeKind.Enum,
        AstNodeKind.EnumVariant,
        AstNodeKind.Trait,
        AstNodeKind.Impl,
        AstNodeKind.Extend,
        AstNodeKind.TypeAlias,
        AstNodeKind.ExternBlock,
        AstNodeKind.TypePointer,
        AstNodeKind.TypeArray,
        AstNodeKind.TypeNamed,
        AstNodeKind.TypeTuple,
        AstNodeKind.TypeCallable,
        AstNodeKind.Block,
        AstNodeKind.StmtLet,
        AstNodeKind.StmtReturn,
        AstNodeKind.StmtDefer,
        AstNodeKind.StmtBreak,
        AstNodeKind.StmtContinue,
        AstNodeKind.StmtWhile,
        AstNodeKind.StmtLoop,
        AstNodeKind.StmtFor,
        AstNodeKind.StmtExpr,
        AstNodeKind.ExprName,
        AstNodeKind.ExprInteger,
        AstNodeKind.ExprString,
        AstNodeKind.ExprBool,
        AstNodeKind.ExprNone,
        AstNodeKind.ExprTuple,
        AstNodeKind.ExprArray,
        AstNodeKind.ExprRepeatArray,
        AstNodeKind.ExprBlock,
        AstNodeKind.ExprUnsafe,
        AstNodeKind.ExprGo,
        AstNodeKind.ExprScope,
        AstNodeKind.ExprIf,
        AstNodeKind.ExprMatch,
        AstNodeKind.ExprClosure,
        AstNodeKind.ExprCall,
        AstNodeKind.ExprMember,
        AstNodeKind.ExprBracket,
        AstNodeKind.ExprStructLiteral,
        AstNodeKind.ExprBinary,
        AstNodeKind.ExprUnary,
        AstNodeKind.ExprQuestion,
        AstNodeKind.ExprCast,
        AstNodeKind.ExprSizeOf,
        AstNodeKind.MatchArm,
        AstNodeKind.CallArgPositional,
        AstNodeKind.CallArgNamed,
        AstNodeKind.StructLiteralField,
        AstNodeKind.ClosureParam,
        AstNodeKind.PatternName,
        AstNodeKind.PatternOr,
        AstNodeKind.PatternTuple,
        AstNodeKind.PatternArray,
        AstNodeKind.PatternPath,
        AstNodeKind.PatternTupleStruct,
        AstNodeKind.PatternStruct,
        AstNodeKind.PatternInteger,
        AstNodeKind.PatternRange,
        AstNodeKind.PatternString,
        AstNodeKind.PatternBool,
        AstNodeKind.PatternNone,
        AstNodeKind.PatternWildcard,
        AstNodeKind.PatternField,
    ]
}

/// Dump spelling of every kind, same order as `kind_order`.
const KIND_NAMES: [String; 79] = [
    "Package",
    "Use",
    "UseItem",
    "Path",
    "PathSegment",
    "Function",
    "ParamRegular",
    "ParamReceiver",
    "GenericParam",
    "WherePredicate",
    "Const",
    "Static",
    "Struct",
    "Field",
    "Enum",
    "EnumVariant",
    "Trait",
    "Impl",
    "Extend",
    "TypeAlias",
    "ExternBlock",
    "TypePointer",
    "TypeArray",
    "TypeNamed",
    "TypeTuple",
    "TypeCallable",
    "Block",
    "StmtLet",
    "StmtReturn",
    "StmtDefer",
    "StmtBreak",
    "StmtContinue",
    "StmtWhile",
    "StmtLoop",
    "StmtFor",
    "StmtExpr",
    "ExprName",
    "ExprInteger",
    "ExprString",
    "ExprBool",
    "ExprNone",
    "ExprTuple",
    "ExprArray",
    "ExprRepeatArray",
    "ExprBlock",
    "ExprUnsafe",
    "ExprGo",
    "ExprScope",
    "ExprIf",
    "ExprMatch",
    "ExprClosure",
    "ExprCall",
    "ExprMember",
    "ExprBracket",
    "ExprStructLiteral",
    "ExprBinary",
    "ExprUnary",
    "ExprQuestion",
    "ExprCast",
    "ExprSizeOf",
    "MatchArm",
    "CallArgPositional",
    "CallArgNamed",
    "StructLiteralField",
    "ClosureParam",
    "PatternName",
    "PatternOr",
    "PatternTuple",
    "PatternArray",
    "PatternPath",
    "PatternTupleStruct",
    "PatternStruct",
    "PatternInteger",
    "PatternRange",
    "PatternString",
    "PatternBool",
    "PatternNone",
    "PatternWildcard",
    "PatternField",
]

/// Variant count of `AstNodeKind`; `kind_at(KIND_COUNT)` is `None`.
pub fn level_kind_count() -> Int {
    return KIND_COUNT
}

/// Kind at `index` in reference order, `None` outside `0 .. KIND_COUNT`.
pub fn level_kind_at(index: Int) -> Option[AstNodeKind] {
    if index < 0 {
        return Option.None
    }
    if index >= KIND_COUNT {
        return Option.None
    }
    let order: [AstNodeKind; 79] = kind_order()
    return Option.Some(order[index])
}

/// Reverse of `kind_order`: the reference index of `kind`.
pub fn level_kind_index(kind: AstNodeKind) -> Int {
    return match kind {
        AstNodeKind.Package => 0,
        AstNodeKind.Use => 1,
        AstNodeKind.UseItem => 2,
        AstNodeKind.Path => 3,
        AstNodeKind.PathSegment => 4,
        AstNodeKind.Function => 5,
        AstNodeKind.ParamRegular => 6,
        AstNodeKind.ParamReceiver => 7,
        AstNodeKind.GenericParam => 8,
        AstNodeKind.WherePredicate => 9,
        AstNodeKind.Const => 10,
        AstNodeKind.Static => 11,
        AstNodeKind.Struct => 12,
        AstNodeKind.Field => 13,
        AstNodeKind.Enum => 14,
        AstNodeKind.EnumVariant => 15,
        AstNodeKind.Trait => 16,
        AstNodeKind.Impl => 17,
        AstNodeKind.Extend => 18,
        AstNodeKind.TypeAlias => 19,
        AstNodeKind.ExternBlock => 20,
        AstNodeKind.TypePointer => 21,
        AstNodeKind.TypeArray => 22,
        AstNodeKind.TypeNamed => 23,
        AstNodeKind.TypeTuple => 24,
        AstNodeKind.TypeCallable => 25,
        AstNodeKind.Block => 26,
        AstNodeKind.StmtLet => 27,
        AstNodeKind.StmtReturn => 28,
        AstNodeKind.StmtDefer => 29,
        AstNodeKind.StmtBreak => 30,
        AstNodeKind.StmtContinue => 31,
        AstNodeKind.StmtWhile => 32,
        AstNodeKind.StmtLoop => 33,
        AstNodeKind.StmtFor => 34,
        AstNodeKind.StmtExpr => 35,
        AstNodeKind.ExprName => 36,
        AstNodeKind.ExprInteger => 37,
        AstNodeKind.ExprString => 38,
        AstNodeKind.ExprBool => 39,
        AstNodeKind.ExprNone => 40,
        AstNodeKind.ExprTuple => 41,
        AstNodeKind.ExprArray => 42,
        AstNodeKind.ExprRepeatArray => 43,
        AstNodeKind.ExprBlock => 44,
        AstNodeKind.ExprUnsafe => 45,
        AstNodeKind.ExprGo => 46,
        AstNodeKind.ExprScope => 47,
        AstNodeKind.ExprIf => 48,
        AstNodeKind.ExprMatch => 49,
        AstNodeKind.ExprClosure => 50,
        AstNodeKind.ExprCall => 51,
        AstNodeKind.ExprMember => 52,
        AstNodeKind.ExprBracket => 53,
        AstNodeKind.ExprStructLiteral => 54,
        AstNodeKind.ExprBinary => 55,
        AstNodeKind.ExprUnary => 56,
        AstNodeKind.ExprQuestion => 57,
        AstNodeKind.ExprCast => 58,
        AstNodeKind.ExprSizeOf => 59,
        AstNodeKind.MatchArm => 60,
        AstNodeKind.CallArgPositional => 61,
        AstNodeKind.CallArgNamed => 62,
        AstNodeKind.StructLiteralField => 63,
        AstNodeKind.ClosureParam => 64,
        AstNodeKind.PatternName => 65,
        AstNodeKind.PatternOr => 66,
        AstNodeKind.PatternTuple => 67,
        AstNodeKind.PatternArray => 68,
        AstNodeKind.PatternPath => 69,
        AstNodeKind.PatternTupleStruct => 70,
        AstNodeKind.PatternStruct => 71,
        AstNodeKind.PatternInteger => 72,
        AstNodeKind.PatternRange => 73,
        AstNodeKind.PatternString => 74,
        AstNodeKind.PatternBool => 75,
        AstNodeKind.PatternNone => 76,
        AstNodeKind.PatternWildcard => 77,
        AstNodeKind.PatternField => 78,
    }
}

/// Dump spelling at `index`; `""` outside the table (the caller emits no node).
pub fn level_kind_name_at(index: Int) -> String {
    if index < 0 {
        return ""
    }
    if index >= KIND_COUNT {
        return ""
    }
    return KIND_NAMES[index]
}

/// Dump spelling of `kind`.
pub fn level_kind_name(kind: AstNodeKind) -> String {
    return level_kind_name_at(level_kind_index(kind))
}

fn kind_or_default(index: Int) -> AstNodeKind {
    let resolved: Option[AstNodeKind] = level_kind_at(index)
    return match resolved {
        Option.Some(kind) => kind,
        Option.None => AstNodeKind.Package,
    }
}

// ---- frozen flags ----------------------------------------------------------

const FLAG_PUBLIC: Int = 1
const FLAG_ASYNC: Int = 2
const FLAG_UNSAFE: Int = 4
const FLAG_MUTABLE: Int = 8
const FLAG_FORMAT_STRING: Int = 16
const FLAG_MOVE_CLOSURE: Int = 32
const FLAG_TERMINATED: Int = 64
const FLAG_EXTERN: Int = 128
const FLAG_DATA: Int = 256
const FLAG_OPAQUE: Int = 512
const FLAG_REST: Int = 1024
const FLAG_POINTER_CONST: Int = 2048
const FLAG_IS_ALIGN: Int = 4096
const FLAG_FOR_AWAIT: Int = 8192
const FLAG_BOOL_VALUE: Int = 16384

// Flag bits are module constants; the package root re-exports them as
// functions because `pub const` is not visible across packages.

pub fn flag_public() -> Int {
    return FLAG_PUBLIC
}

pub fn flag_async() -> Int {
    return FLAG_ASYNC
}

pub fn flag_unsafe() -> Int {
    return FLAG_UNSAFE
}

pub fn flag_mutable() -> Int {
    return FLAG_MUTABLE
}

pub fn flag_format_string() -> Int {
    return FLAG_FORMAT_STRING
}

pub fn flag_move_closure() -> Int {
    return FLAG_MOVE_CLOSURE
}

pub fn flag_terminated() -> Int {
    return FLAG_TERMINATED
}

pub fn flag_extern() -> Int {
    return FLAG_EXTERN
}

pub fn flag_data() -> Int {
    return FLAG_DATA
}

pub fn flag_opaque() -> Int {
    return FLAG_OPAQUE
}

pub fn flag_rest() -> Int {
    return FLAG_REST
}

pub fn flag_pointer_const() -> Int {
    return FLAG_POINTER_CONST
}

pub fn flag_is_align() -> Int {
    return FLAG_IS_ALIGN
}

pub fn flag_for_await() -> Int {
    return FLAG_FOR_AWAIT
}

pub fn flag_bool_value() -> Int {
    return FLAG_BOOL_VALUE
}

/// `public` when the visibility bit is set, else `private`.
pub fn level_vis_name(flags: Int) -> String {
    let masked: Int = flags & FLAG_PUBLIC
    if masked != 0 {
        return "public"
    }
    return "private"
}

// ---- frozen operator / receiver codes --------------------------------------

const BINARY_OP_COUNT: Int = 19
const UNARY_OP_COUNT: Int = 7
const RECEIVER_COUNT: Int = 5

/// Operator spellings in code order (code 1..19 = index + 1).
const BINARY_OP_TEXT: [String; 19] = [
    "=",
    "||",
    "&&",
    "|",
    "^",
    "&",
    "<<",
    ">>",
    "+",
    "-",
    "*",
    "/",
    "%",
    "==",
    "!=",
    ">",
    ">=",
    "<",
    "<=",
]

/// Dump spellings in code order.
const BINARY_OP_NAMES: [String; 19] = [
    "Assign",
    "OrOr",
    "AndAnd",
    "BitOr",
    "BitXor",
    "BitAnd",
    "Shl",
    "Shr",
    "Add",
    "Sub",
    "Mul",
    "Div",
    "Rem",
    "EqEq",
    "BangEq",
    "Gt",
    "GtEq",
    "Lt",
    "LtEq",
]

/// Unary operator spellings in code order.
const UNARY_OP_TEXT: [String; 7] = [
    "!",
    "~",
    "-",
    "await",
    "spawn",
    "*",
    "&",
]

/// Unary op dump spellings in code order.
const UNARY_OP_NAMES: [String; 7] = [
    "Not",
    "BitNot",
    "Neg",
    "Await",
    "Spawn",
    "Deref",
    "AddressOf",
]

/// Receiver dump spellings in code order (1 = readonly .. 5 = shared).
const RECEIVER_NAMES: [String; 5] = [
    "readonly",
    "mutable",
    "move",
    "exclusive",
    "shared",
]

/// Binary operator code for the spelling `text`, `0` when unknown.
pub fn level_binary_op_code(text: StringView) -> Int {
    var index: Int = 0
    while index < BINARY_OP_COUNT {
        if text.order(BINARY_OP_TEXT[index].view()) == 0 {
            return index + 1
        }
        index = index + 1
    }
    return 0
}

/// Dump spelling of binary operator code, `""` when unknown.
pub fn level_binary_op_name(code: Int) -> String {
    if code < 1 {
        return ""
    }
    if code > BINARY_OP_COUNT {
        return ""
    }
    return BINARY_OP_NAMES[code - 1]
}

/// Unary operator code for the spelling `text`, `0` when unknown.
pub fn level_unary_op_code(text: StringView) -> Int {
    var index: Int = 0
    while index < UNARY_OP_COUNT {
        if text.order(UNARY_OP_TEXT[index].view()) == 0 {
            return index + 1
        }
        index = index + 1
    }
    return 0
}

/// Dump spelling of unary operator code, `""` when unknown.
pub fn level_unary_op_name(code: Int) -> String {
    if code < 1 {
        return ""
    }
    if code > UNARY_OP_COUNT {
        return ""
    }
    return UNARY_OP_NAMES[code - 1]
}

/// Receiver dump spelling (1..5), `""` when unknown.
pub fn level_receiver_name(code: Int) -> String {
    if code < 1 {
        return ""
    }
    if code > RECEIVER_COUNT {
        return ""
    }
    return RECEIVER_NAMES[code - 1]
}

// ---- frozen slot layout ----------------------------------------------------

/// One child edge: node id, next edge id (`0 - 1` = end) and interned label.
pub struct AstEdge {
    edge_node: Int,
    edge_next: Int,
    edge_label: Int,
}

/// One arena slot. Scalars only: byte span, aux span, flags, detail, interned
/// name/text ids and the child list head/tail/count.
pub struct AstNode {
    node_kind: AstNodeKind,
    node_start: Int,
    node_end: Int,
    node_aux_start: Int,
    node_aux_end: Int,
    node_flags: Int,
    node_detail: Int,
    node_name: Int,
    node_text: Int,
    node_child_first: Int,
    node_child_tail: Int,
    node_child_count: Int,
}

/// The arena: append-only node slots, edge pool and interned string pool.
pub struct AstArena {
    arena_nodes: Vec[AstNode],
    arena_edges: Vec[AstEdge],
    arena_strings: Vec[String],
}

/// Zero-length view for "absent"; a local `String` has no destructor, so the
/// literal is never released.
fn empty_view() -> StringView {
    let empty: String = ""
    return empty.view()
}

impl AstArena {
    /// Empty arena. String id 0 is always the empty string, so absent
    /// name/text/label ids can resolve to it instead of a null view.
    pub fn new() -> AstArena {
        let nodes: Vec[AstNode] = Vec.new(8)
        let edges: Vec[AstEdge] = Vec.new(8)
        var strings: Vec[String] = Vec.new(4)
        strings.push("")
        return AstArena {
            arena_nodes: nodes,
            arena_edges: edges,
            arena_strings: strings,
        }
    }

    /// Number of live node slots; the id a new node will get is this value.
    pub fn len(&self) -> Int {
        let nodes: Vec[AstNode] = self.arena_nodes
        return nodes.len()
    }

    /// Whether `id` names a live slot.
    pub fn node_valid(&self, id: Int) -> Bool {
        if id < 0 {
            return false
        }
        let nodes: Vec[AstNode] = self.arena_nodes
        return id < nodes.len()
    }

    /// Borrowed slot pointer, empty pointer when `id` is out of range.
    pub fn node_at(&self, id: Int) -> *mut AstNode {
        let empty: *mut AstNode = none
        if id < 0 {
            return empty
        }
        let nodes: Vec[AstNode] = self.arena_nodes
        if id >= nodes.len() {
            return empty
        }
        return nodes.get(id)
    }

    /// Kind of `id`; `Package` when the id is out of range (callers that need
    /// to distinguish invalid ids use `node_valid`).
    pub fn node_kind(&self, id: Int) -> AstNodeKind {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return AstNodeKind.Package
        }
        return unsafe { (*slot).node_kind }
    }

    pub fn node_start(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_start }
    }

    pub fn node_end(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_end }
    }

    /// Byte span of `id`; `Span(0, 0)` when the id is out of range.
    pub fn node_span(&self, id: Int) -> Span {
        let start: Int = self.node_start(id)
        let end: Int = self.node_end(id)
        return Span.new(start, end)
    }

    pub fn node_aux_start(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_aux_start }
    }

    pub fn node_aux_end(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_aux_end }
    }

    /// Second span of `id`; `Span(0, 0)` means "no second span".
    pub fn node_aux_span(&self, id: Int) -> Span {
        let start: Int = self.node_aux_start(id)
        let end: Int = self.node_aux_end(id)
        return Span.new(start, end)
    }

    pub fn node_flags(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_flags }
    }

    /// Whether bit `flag` is set on `id`.
    pub fn node_has_flag(&self, id: Int, flag: Int) -> Bool {
        let flags: Int = self.node_flags(id)
        let masked: Int = flags & flag
        return masked != 0
    }

    pub fn node_detail(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_detail }
    }

    /// Borrowed view of the interned string `string_id`; out-of-range ids view
    /// the empty string. The view borrows the arena: it dies with the arena.
    pub fn string_at(&self, string_id: Int) -> StringView {
        var id: Int = string_id
        let strings: Vec[String] = self.arena_strings
        if id < 0 {
            id = 0
        }
        if id >= strings.len() {
            id = 0
        }
        let slot: *mut String = strings.get(id)
        let empty: *mut String = none
        if slot == empty {
            return empty_view()
        }
        let text: String = unsafe { *slot }
        return text.view()
    }

    /// Borrowed view of the node's interned name (`""` when absent).
    pub fn node_name(&self, id: Int) -> StringView {
        let name_id: Int = self.node_name_id(id)
        return self.string_at(name_id)
    }

    /// Interned id of the node's name, `0 - 1` when absent.
    pub fn node_name_id(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0 - 1
        }
        return unsafe { (*slot).node_name }
    }

    /// Borrowed view of the node's interned text (`""` when absent).
    pub fn node_text(&self, id: Int) -> StringView {
        let text_id: Int = self.node_text_id(id)
        return self.string_at(text_id)
    }

    /// Interned id of the node's text, `0 - 1` when absent.
    pub fn node_text_id(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0 - 1
        }
        return unsafe { (*slot).node_text }
    }

    /// Number of direct children of `id`; `0` when the id is out of range.
    pub fn node_child_count(&self, id: Int) -> Int {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0
        }
        return unsafe { (*slot).node_child_count }
    }

    fn child_edge_id(&self, id: Int, index: Int) -> Int {
        if index < 0 {
            return 0 - 1
        }
        let count: Int = self.node_child_count(id)
        if index >= count {
            return 0 - 1
        }
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0 - 1
        }
        var edge: Int = unsafe { (*slot).node_child_first }
        var remaining: Int = index
        let edges: Vec[AstEdge] = self.arena_edges
        while remaining > 0 && edge >= 0 {
            let edge_slot: *mut AstEdge = edges.get(edge)
            let no_edge: *mut AstEdge = none
            if edge_slot == no_edge {
                return 0 - 1
            }
            edge = unsafe { (*edge_slot).edge_next }
            remaining = remaining - 1
        }
        return edge
    }

    /// Child node id at `index` in insertion order; `0 - 1` out of range.
    pub fn node_child_node(&self, id: Int, index: Int) -> Int {
        let edge: Int = self.child_edge_id(id, index)
        if edge < 0 {
            return 0 - 1
        }
        let edges: Vec[AstEdge] = self.arena_edges
        let edge_slot: *mut AstEdge = edges.get(edge)
        let no_edge: *mut AstEdge = none
        if edge_slot == no_edge {
            return 0 - 1
        }
        return unsafe { (*edge_slot).edge_node }
    }

    /// Borrowed view of the child path label at `index`; `""` out of range.
    pub fn node_child_label(&self, id: Int, index: Int) -> StringView {
        let edge: Int = self.child_edge_id(id, index)
        if edge < 0 {
            return empty_view()
        }
        let edges: Vec[AstEdge] = self.arena_edges
        let edge_slot: *mut AstEdge = edges.get(edge)
        let no_edge: *mut AstEdge = none
        if edge_slot == no_edge {
            return empty_view()
        }
        let label_id: Int = unsafe { (*edge_slot).edge_label }
        return self.string_at(label_id)
    }

    /// Copy of the ordered child node ids; the caller owns the vector.
    pub fn node_children(&self, id: Int) -> Vec[Int] {
        let count: Int = self.node_child_count(id)
        var ids: Vec[Int] = Vec.new(count)
        var index: Int = 0
        while index < count {
            let child: Int = self.node_child_node(id, index)
            ids.push(child)
            index = index + 1
        }
        return ids
    }

    /// Appends one node slot and returns its id (append order = stable id).
    pub fn node_new(var self, kind: AstNodeKind, start: Int, end: Int) -> Int {
        var nodes: Vec[AstNode] = self.arena_nodes
        let id: Int = nodes.len()
        nodes.push(AstNode {
            node_kind: kind,
            node_start: start,
            node_end: end,
            node_aux_start: 0,
            node_aux_end: 0,
            node_flags: 0,
            node_detail: 0,
            node_name: 0 - 1,
            node_text: 0 - 1,
            node_child_first: 0 - 1,
            node_child_tail: 0 - 1,
            node_child_count: 0,
        })
        self.arena_nodes = nodes
        return id
    }

    /// Copies `text` into the string pool and returns its id. The arena owns
    /// the copy; the caller keeps ownership of `text`.
    pub fn intern(var self, text: String) -> Int {
        let owned: String = text.view().copy()
        var strings: Vec[String] = self.arena_strings
        let id: Int = strings.len()
        strings.push(owned)
        self.arena_strings = strings
        return id
    }

    pub fn node_set_kind(var self, id: Int, kind: AstNodeKind) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        unsafe {
            (*slot).node_kind = kind;
        }
        return true
    }

    pub fn node_set_span(var self, id: Int, start: Int, end: Int) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        unsafe {
            (*slot).node_start = start;
            (*slot).node_end = end;
        }
        return true
    }

    pub fn node_set_aux_span(var self, id: Int, start: Int, end: Int) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        unsafe {
            (*slot).node_aux_start = start;
            (*slot).node_aux_end = end;
        }
        return true
    }

    pub fn node_set_name(var self, id: Int, name: String) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        let name_id: Int = self.intern(name)
        unsafe {
            (*slot).node_name = name_id;
        }
        return true
    }

    pub fn node_set_text(var self, id: Int, text: String) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        let text_id: Int = self.intern(text)
        unsafe {
            (*slot).node_text = text_id;
        }
        return true
    }

    pub fn node_set_flags(var self, id: Int, flags: Int) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        unsafe {
            (*slot).node_flags = flags;
        }
        return true
    }

    pub fn node_add_flag(var self, id: Int, flag: Int) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        let previous: Int = unsafe { (*slot).node_flags }
        unsafe {
            (*slot).node_flags = previous | flag;
        }
        return true
    }

    pub fn node_set_detail(var self, id: Int, detail: Int) -> Bool {
        let slot: *mut AstNode = self.node_at(id)
        let empty: *mut AstNode = none
        if slot == empty {
            return false
        }
        unsafe {
            (*slot).node_detail = detail;
        }
        return true
    }

    /// Appends a labelled child edge to `parent` and returns the edge id.
    /// `label` is the structured path segment (`path`, `generic.0`, ...); the
    /// arena interns a copy, so the caller keeps ownership of `label`.
    pub fn node_push_child(var self, parent: Int, label: String, child: Int) -> Int {
        let slot: *mut AstNode = self.node_at(parent)
        let empty: *mut AstNode = none
        if slot == empty {
            return 0 - 1
        }
        let label_id: Int = self.intern(label)
        var edges: Vec[AstEdge] = self.arena_edges
        let edge_id: Int = edges.len()
        edges.push(AstEdge {
            edge_node: child,
            edge_next: 0 - 1,
            edge_label: label_id,
        })
        let tail: Int = unsafe { (*slot).node_child_tail }
        if tail < 0 {
            unsafe {
                (*slot).node_child_first = edge_id;
            }
        } else {
            let tail_slot: *mut AstEdge = edges.get(tail)
            let no_edge: *mut AstEdge = none
            if tail_slot == no_edge {
                return 0 - 1
            }
            unsafe {
                (*tail_slot).edge_next = edge_id;
            }
        }
        let count: Int = unsafe { (*slot).node_child_count }
        unsafe {
            (*slot).node_child_tail = edge_id;
            (*slot).node_child_count = count + 1;
        }
        self.arena_edges = edges
        return edge_id
    }
}

// ---- opaque handle surface (the package-root `ast_*` wrappers forward here) --
//
// The handle is the address of a heap `AstArena`. Every entry point copies the
// three-word arena header into a local value, runs the typed method on that
// local, and copies the header back for mutators. That keeps the private layout
// out of the caller's type universe and uses only forms this repository already
// proves: a whole-struct copy through a pointer (`let state: MapState = unsafe
// { (*map.state) }` in std.hashmap) and a `var self` call on a local binding.

fn handle_typed(handle: *mut U8) -> *mut AstArena {
    let typed: *mut AstArena = unsafe { handle as *mut AstArena }
    return typed
}

fn arena_read(handle: *mut U8) -> AstArena {
    let typed: *mut AstArena = handle_typed(handle)
    let value: AstArena = unsafe { *typed }
    return value
}

fn arena_write(handle: *mut U8, value: AstArena) -> Int {
    let typed: *mut AstArena = handle_typed(handle)
    unsafe {
        *typed = value;
    }
    return 0
}

/// Allocates a heap arena and returns its address as an opaque handle.
/// Empty pointer means the allocation failed.
pub fn arena_new() -> *mut U8 {
    let raw: *mut U8 = alloc_bytes(sizeof(AstArena))
    let empty: *mut U8 = none
    if raw == empty {
        return empty
    }
    let typed: *mut AstArena = handle_typed(raw)
    let value: AstArena = AstArena.new()
    unsafe {
        *typed = value;
    }
    return raw
}

/// Releases every block the arena owns and the arena block itself. Returns `0`
/// on success (the release status of the handle block) and `0 - 1` for an
/// empty handle.
pub fn arena_release(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let typed: *mut AstArena = handle_typed(handle)
    let strings: Vec[String] = unsafe { (*typed).arena_strings }
    let nodes: Vec[AstNode] = unsafe { (*typed).arena_nodes }
    let edges: Vec[AstEdge] = unsafe { (*typed).arena_edges }
    var index: Int = 0
    while index < strings.len() {
        let slot: *mut String = strings.get(index)
        let no_slot: *mut String = none
        if slot != no_slot {
            let owned: String = unsafe { *slot }
            let freed: Int = free_string(owned)
        }
        index = index + 1
    }
    strings.free()
    nodes.free()
    edges.free()
    let released: Int = release_bytes(handle)
    return released
}

pub fn arena_len(handle: *mut U8) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.len()
}

pub fn arena_node_valid(handle: *mut U8, id: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_valid(id)
}

pub fn arena_node_new(handle: *mut U8, kind_index: Int, start: Int, end: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var arena: AstArena = arena_read(handle)
    let kind: AstNodeKind = kind_or_default(kind_index)
    let id: Int = arena.node_new(kind, start, end)
    let written: Int = arena_write(handle, arena)
    return id
}

pub fn arena_node_kind_index(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let arena: AstArena = arena_read(handle)
    if !arena.node_valid(id) {
        return 0 - 1
    }
    let kind: AstNodeKind = arena.node_kind(id)
    return level_kind_index(kind)
}

pub fn arena_node_kind_name(handle: *mut U8, id: Int) -> String {
    let index: Int = arena_node_kind_index(handle, id)
    return level_kind_name_at(index)
}

pub fn arena_node_span_start(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_start(id)
}

pub fn arena_node_span_end(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_end(id)
}

pub fn arena_node_set_span(handle: *mut U8, id: Int, start: Int, end: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_span(id, start, end)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_aux_span_start(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_aux_start(id)
}

pub fn arena_node_aux_span_end(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_aux_end(id)
}

pub fn arena_node_set_aux_span(handle: *mut U8, id: Int, start: Int, end: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_aux_span(id, start, end)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_name(handle: *mut U8, id: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return ""
    }
    let arena: AstArena = arena_read(handle)
    let viewed: StringView = arena.node_name(id)
    return viewed.copy()
}

pub fn arena_node_text(handle: *mut U8, id: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return ""
    }
    let arena: AstArena = arena_read(handle)
    let viewed: StringView = arena.node_text(id)
    return viewed.copy()
}

pub fn arena_node_set_name(handle: *mut U8, id: Int, name: String) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_name(id, name)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_set_text(handle: *mut U8, id: Int, text: String) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_text(id, text)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_flags(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_flags(id)
}

pub fn arena_node_set_flags(handle: *mut U8, id: Int, flags: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_flags(id, flags)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_add_flag(handle: *mut U8, id: Int, flag: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_add_flag(id, flag)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_has_flag(handle: *mut U8, id: Int, flag: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_has_flag(id, flag)
}

pub fn arena_node_detail(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_detail(id)
}

pub fn arena_node_set_detail(handle: *mut U8, id: Int, detail: Int) -> Bool {
    let empty: *mut U8 = none
    if handle == empty {
        return false
    }
    var arena: AstArena = arena_read(handle)
    let updated: Bool = arena.node_set_detail(id, detail)
    let written: Int = arena_write(handle, arena)
    return updated
}

pub fn arena_node_child_count(handle: *mut U8, id: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_child_count(id)
}

pub fn arena_node_child_at(handle: *mut U8, id: Int, index: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    let arena: AstArena = arena_read(handle)
    return arena.node_child_node(id, index)
}

pub fn arena_node_child_label(handle: *mut U8, id: Int, index: Int) -> String {
    let empty: *mut U8 = none
    if handle == empty {
        return ""
    }
    let arena: AstArena = arena_read(handle)
    let viewed: StringView = arena.node_child_label(id, index)
    return viewed.copy()
}

pub fn arena_node_push_child(handle: *mut U8, id: Int, label: String, child: Int) -> Int {
    let empty: *mut U8 = none
    if handle == empty {
        return 0 - 1
    }
    var arena: AstArena = arena_read(handle)
    let edge: Int = arena.node_push_child(id, label, child)
    let written: Int = arena_write(handle, arena)
    return edge
}

/// Variant count of `AstNodeKind` (79).
pub fn arena_kind_count() -> Int {
    return KIND_COUNT
}

/// Dump spelling at `index`, `""` outside the table.
pub fn arena_kind_name_at(index: Int) -> String {
    return level_kind_name_at(index)
}

/// Code of the binary operator spelling `text`, `0` when unknown.
pub fn arena_binary_op_code(text: StringView) -> Int {
    return level_binary_op_code(text)
}

/// Dump spelling of binary operator code, `""` when unknown.
pub fn arena_binary_op_name(code: Int) -> String {
    return level_binary_op_name(code)
}

/// Code of the unary operator spelling `text`, `0` when unknown.
pub fn arena_unary_op_code(text: StringView) -> Int {
    return level_unary_op_code(text)
}

/// Dump spelling of unary operator code, `""` when unknown.
pub fn arena_unary_op_name(code: Int) -> String {
    return level_unary_op_name(code)
}

/// Receiver dump spelling (1..5), `""` when unknown.
pub fn arena_receiver_name(code: Int) -> String {
    return level_receiver_name(code)
}

/// `public`/`private` for the visibility bit.
pub fn arena_vis_name(flags: Int) -> String {
    return level_vis_name(flags)
}
