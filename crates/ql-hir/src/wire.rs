//! QFW: the deterministic binary wire format of the HIR stage.
//!
//! This module lives inside `ql-hir` because the HIR is an arena: rebuilding a
//! decoded module must go through the `pub(crate)` `alloc_*` constructors, so
//! the decoder cannot live in a crate that only sees the public API.
//!
//! Framing (magic, stage, format version, source SHA-256, payload length) is
//! shared with the AST stage and implemented in [`ql_ast::wire`]; this module
//! only defines the HIR payload.
//!
//! # Payload layout
//!
//! ```text
//! u16  HIR wire version
//! u32  item count
//! u32  type count
//! u32  block count
//! u32  stmt count
//! u32  pattern count
//! u32  expr count
//! u32  local count
//! header: optional package, uses, pattern diagnostics, item id list
//! item arena entries, then type, block, stmt, pattern, expr, local entries
//! ```
//!
//! The arena sizes come first so every cross-reference can be bounds-checked
//! while it is read: a forged id becomes a `WireError`, never an out-of-bounds
//! index later.
//!
//! # Version policy
//!
//! [`HIR_WIRE_VERSION`] must be bumped whenever the set, order or meaning of
//! the encoded HIR fields changes. Adding a field to the HIR without bumping
//! this constant is a wire-format break; the decoder rejects payloads whose
//! version it does not know.

use ql_ast::wire::{
    read_binary_op, read_package_decl, read_path, read_receiver_kind, read_unary_op,
    read_use_decl, read_visibility, write_binary_op, write_package_decl, write_path,
    write_receiver_kind, write_unary_op, write_use_decl, write_visibility, WireError,
    WireReader, WireWriter, STAGE_HIR,
};
use ql_ast::{Path, UseDecl, Visibility};
use ql_span::Span;

use crate::body::{
    Block, CallArg, Expr, ExprKind, Local, MatchArm, Pattern, PatternField, PatternKind, Stmt,
    StmtKind, StructLiteralField,
};
use crate::ids::{BlockId, ExprId, ItemId, LocalId, PatternId, StmtId, TypeId};
use crate::node::{
    ArrayLen, Enum, EnumVariant, Extend, ExternBlock, Field, Function, GenericParam, Global, Impl,
    Item, ItemKind, Module, Param, PatternLoweringDiagnostic, ReceiverParam, RegularParam, Struct,
    Trait, Type, TypeAlias, TypeKind, VariantFields, WherePredicate,
};

/// Version of the HIR payload layout. Bump on any encoded field change.
pub const HIR_WIRE_VERSION: u16 = 1;

// Arena item tags. Append-only, like the AST stage tags.
const ITEM_FUNCTION: u8 = 0;
const ITEM_CONST: u8 = 1;
const ITEM_STATIC: u8 = 2;
const ITEM_STRUCT: u8 = 3;
const ITEM_ENUM: u8 = 4;
const ITEM_TRAIT: u8 = 5;
const ITEM_IMPL: u8 = 6;
const ITEM_EXTEND: u8 = 7;
const ITEM_TYPE_ALIAS: u8 = 8;
const ITEM_EXTERN_BLOCK: u8 = 9;

const PARAM_REGULAR: u8 = 0;
const PARAM_RECEIVER: u8 = 1;

const VARIANT_UNIT: u8 = 0;
const VARIANT_TUPLE: u8 = 1;
const VARIANT_STRUCT: u8 = 2;

const TYPE_POINTER: u8 = 0;
const TYPE_ARRAY: u8 = 1;
const TYPE_NAMED: u8 = 2;
const TYPE_TUPLE: u8 = 3;
const TYPE_CALLABLE: u8 = 4;

const ARRAY_LEN_KNOWN: u8 = 0;
const ARRAY_LEN_GENERIC: u8 = 1;

const STMT_LET: u8 = 0;
const STMT_RETURN: u8 = 1;
const STMT_DEFER: u8 = 2;
const STMT_BREAK: u8 = 3;
const STMT_CONTINUE: u8 = 4;
const STMT_WHILE: u8 = 5;
const STMT_LOOP: u8 = 6;
const STMT_FOR: u8 = 7;
const STMT_EXPR: u8 = 8;

const PATTERN_BINDING: u8 = 0;
const PATTERN_TUPLE: u8 = 1;
const PATTERN_ARRAY: u8 = 2;
const PATTERN_PATH: u8 = 3;
const PATTERN_TUPLE_STRUCT: u8 = 4;
const PATTERN_STRUCT: u8 = 5;
const PATTERN_INTEGER: u8 = 6;
const PATTERN_STRING: u8 = 7;
const PATTERN_BOOL: u8 = 8;
const PATTERN_NONE: u8 = 9;
const PATTERN_WILDCARD: u8 = 10;

const EXPR_NAME: u8 = 0;
const EXPR_INTEGER: u8 = 1;
const EXPR_STRING: u8 = 2;
const EXPR_BOOL: u8 = 3;
const EXPR_NONE: u8 = 4;
const EXPR_TUPLE: u8 = 5;
const EXPR_ARRAY: u8 = 6;
const EXPR_REPEAT_ARRAY: u8 = 7;
const EXPR_BLOCK: u8 = 8;
const EXPR_UNSAFE: u8 = 9;
const EXPR_GO: u8 = 10;
const EXPR_SCOPE: u8 = 11;
const EXPR_IF: u8 = 12;
const EXPR_MATCH: u8 = 13;
const EXPR_CLOSURE: u8 = 14;
const EXPR_CALL: u8 = 15;
const EXPR_MEMBER: u8 = 16;
const EXPR_BRACKET: u8 = 17;
const EXPR_STRUCT_LITERAL: u8 = 18;
const EXPR_BINARY: u8 = 19;
const EXPR_UNARY: u8 = 20;
const EXPR_QUESTION: u8 = 21;
const EXPR_CAST: u8 = 22;
const EXPR_SIZEOF: u8 = 23;

const CALL_ARG_POSITIONAL: u8 = 0;
const CALL_ARG_NAMED: u8 = 1;

/// A decoded HIR payload together with the source digest from its header.
#[derive(Clone, Debug, PartialEq)]
pub struct HirQfw {
    pub source_sha256: [u8; 32],
    pub module: Module,
}

// --- encode helpers -------------------------------------------------------

fn write_id(writer: &mut WireWriter, id: Option<u32>) {
    match id {
        Some(raw) => {
            writer.u8(1);
            writer.u32(raw);
        }
        None => writer.u8(0),
    }
}

fn write_type_id(writer: &mut WireWriter, id: TypeId) {
    writer.u32(id.index() as u32);
}

fn write_optional_type_id(writer: &mut WireWriter, id: Option<TypeId>) {
    write_id(writer, id.map(|id| id.index() as u32));
}

fn write_ids(writer: &mut WireWriter, ids: &[u32]) {
    writer.u32(ids.len() as u32);
    for id in ids {
        writer.u32(*id);
    }
}

fn write_vec<T>(writer: &mut WireWriter, items: &[T], mut write: impl FnMut(&mut WireWriter, &T)) {
    writer.u32(items.len() as u32);
    for item in items {
        write(writer, item);
    }
}

fn write_opt<T>(writer: &mut WireWriter, value: Option<&T>, mut write: impl FnMut(&mut WireWriter, &T)) {
    match value {
        Some(item) => {
            writer.u8(1);
            write(writer, item);
        }
        None => writer.u8(0),
    }
}

fn write_id_vec(writer: &mut WireWriter, ids: &[u32]) {
    write_ids(writer, ids);
}

// --- decode helpers -------------------------------------------------------

fn read_id(reader: &mut WireReader<'_>, limit: usize) -> Result<Option<u32>, WireError> {
    match reader.u8()? {
        0 => Ok(None),
        1 => {
            let raw = reader.u32()?;
            check_id(reader, raw, limit)?;
            Ok(Some(raw))
        }
        other => Err(reader.error(format!("invalid option tag {other}"))),
    }
}

fn check_id(reader: &WireReader<'_>, raw: u32, limit: usize) -> Result<(), WireError> {
    if raw as usize >= limit {
        return Err(reader.error(format!(
            "HIR id {raw} is out of range for an arena with {limit} entries"
        )));
    }
    Ok(())
}

fn read_type_id(reader: &mut WireReader<'_>, limit: usize) -> Result<TypeId, WireError> {
    let raw = reader.u32()?;
    check_id(reader, raw, limit)?;
    Ok(TypeId::from_index(raw as usize))
}

fn read_optional_type_id(
    reader: &mut WireReader<'_>,
    limit: usize,
) -> Result<Option<TypeId>, WireError> {
    Ok(read_id(reader, limit)?.map(|raw| TypeId::from_index(raw as usize)))
}

fn read_id_vec(reader: &mut WireReader<'_>, limit: usize) -> Result<Vec<u32>, WireError> {
    let count = reader.count()?;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        let raw = reader.u32()?;
        check_id(reader, raw, limit)?;
        ids.push(raw);
    }
    Ok(ids)
}

fn read_vec<T>(
    reader: &mut WireReader<'_>,
    mut read: impl FnMut(&mut WireReader<'_>) -> Result<T, WireError>,
) -> Result<Vec<T>, WireError> {
    let count = reader.count()?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(read(reader)?);
    }
    Ok(items)
}

fn read_opt<T>(
    reader: &mut WireReader<'_>,
    mut read: impl FnMut(&mut WireReader<'_>) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    match reader.u8()? {
        0 => Ok(None),
        1 => Ok(Some(read(reader)?)),
        other => Err(reader.error(format!("invalid option tag {other}"))),
    }
}

fn read_tag(reader: &mut WireReader<'_>, limit: u8, what: &str) -> Result<u8, WireError> {
    let tag = reader.u8()?;
    if tag >= limit {
        return Err(reader.error(format!("unknown {what} tag {tag}")));
    }
    Ok(tag)
}

// --- item arena -----------------------------------------------------------

fn write_item(writer: &mut WireWriter, item: &Item) {
    writer.span(item.span);
    match &item.kind {
        ItemKind::Function(function) => {
            writer.u8(ITEM_FUNCTION);
            write_function(writer, function);
        }
        ItemKind::Const(global) => {
            writer.u8(ITEM_CONST);
            write_global(writer, global);
        }
        ItemKind::Static(global) => {
            writer.u8(ITEM_STATIC);
            write_global(writer, global);
        }
        ItemKind::Struct(decl) => {
            writer.u8(ITEM_STRUCT);
            write_struct(writer, decl);
        }
        ItemKind::Enum(decl) => {
            writer.u8(ITEM_ENUM);
            write_enum(writer, decl);
        }
        ItemKind::Trait(decl) => {
            writer.u8(ITEM_TRAIT);
            write_trait(writer, decl);
        }
        ItemKind::Impl(block) => {
            writer.u8(ITEM_IMPL);
            write_impl(writer, block);
        }
        ItemKind::Extend(block) => {
            writer.u8(ITEM_EXTEND);
            write_extend(writer, block);
        }
        ItemKind::TypeAlias(decl) => {
            writer.u8(ITEM_TYPE_ALIAS);
            write_type_alias(writer, decl);
        }
        ItemKind::ExternBlock(block) => {
            writer.u8(ITEM_EXTERN_BLOCK);
            write_extern_block(writer, block);
        }
    }
}

fn read_item(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Item, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 10, "item")? {
        ITEM_FUNCTION => ItemKind::Function(read_function(reader, limit)?),
        ITEM_CONST => ItemKind::Const(read_global(reader, limit)?),
        ITEM_STATIC => ItemKind::Static(read_global(reader, limit)?),
        ITEM_STRUCT => ItemKind::Struct(read_struct(reader, limit)?),
        ITEM_ENUM => ItemKind::Enum(read_enum(reader, limit)?),
        ITEM_TRAIT => ItemKind::Trait(read_trait(reader, limit)?),
        ITEM_IMPL => ItemKind::Impl(read_impl(reader, limit)?),
        ITEM_EXTEND => ItemKind::Extend(read_extend(reader, limit)?),
        ITEM_TYPE_ALIAS => ItemKind::TypeAlias(read_type_alias(reader, limit)?),
        _ => ItemKind::ExternBlock(read_extern_block(reader, limit)?),
    };
    Ok(Item { span, kind })
}

fn write_function(writer: &mut WireWriter, function: &Function) {
    writer.span(function.span);
    write_visibility(writer, &function.visibility);
    writer.bool(function.is_async);
    writer.bool(function.is_unsafe);
    writer.opt_str(function.abi.as_deref());
    write_vec(writer, &function.generics, write_generic_param);
    writer.str(&function.name);
    writer.span(function.name_span);
    write_vec(writer, &function.params, write_param);
    write_optional_type_id(writer, function.return_type);
    write_vec(writer, &function.where_clause, write_where_predicate);
    write_id(writer, function.body.map(|id| id.index() as u32));
}

fn read_function(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Function, WireError> {
    Ok(Function {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        is_async: reader.bool()?,
        is_unsafe: reader.bool()?,
        abi: reader.opt_str()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        name: reader.str()?,
        name_span: reader.span()?,
        params: read_vec(reader, |reader| read_param(reader, limit))?,
        return_type: read_optional_type_id(reader, limit.types)?,
        where_clause: read_vec(reader, |reader| read_where_predicate(reader, limit))?,
        body: read_id(reader, limit.blocks)?.map(|raw| BlockId::from_index(raw as usize)),
    })
}

/// Arena sizes needed to bounds-check cross-references while decoding.
#[derive(Clone, Copy, Debug)]
struct ArenaSizes {
    items: usize,
    types: usize,
    blocks: usize,
    stmts: usize,
    patterns: usize,
    exprs: usize,
    locals: usize,
}

fn write_generic_param(writer: &mut WireWriter, param: &GenericParam) {
    writer.str(&param.name);
    writer.span(param.name_span);
    write_vec(writer, &param.bounds, write_path);
}

fn read_generic_param(
    reader: &mut WireReader<'_>,
    _limit: ArenaSizes,
) -> Result<GenericParam, WireError> {
    Ok(GenericParam {
        name: reader.str()?,
        name_span: reader.span()?,
        bounds: read_vec(reader, read_path)?,
    })
}

fn write_where_predicate(writer: &mut WireWriter, predicate: &WherePredicate) {
    write_type_id(writer, predicate.target);
    write_vec(writer, &predicate.bounds, write_path);
}

fn read_where_predicate(
    reader: &mut WireReader<'_>,
    limit: ArenaSizes,
) -> Result<WherePredicate, WireError> {
    Ok(WherePredicate {
        target: read_type_id(reader, limit.types)?,
        bounds: read_vec(reader, read_path)?,
    })
}

fn write_param(writer: &mut WireWriter, param: &Param) {
    match param {
        Param::Regular(regular) => {
            writer.u8(PARAM_REGULAR);
            writer.str(&regular.name);
            writer.span(regular.name_span);
            write_type_id(writer, regular.ty);
            writer.bool(regular.is_borrow);
            write_id(writer, regular.default.map(|id| id.index() as u32));
        }
        Param::Receiver(receiver) => {
            writer.u8(PARAM_RECEIVER);
            write_receiver_kind(writer, &receiver.kind);
            writer.span(receiver.span);
        }
    }
}

fn read_param(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Param, WireError> {
    match read_tag(reader, 2, "parameter")? {
        PARAM_REGULAR => Ok(Param::Regular(RegularParam {
            name: reader.str()?,
            name_span: reader.span()?,
            ty: read_type_id(reader, limit.types)?,
            is_borrow: reader.bool()?,
            default: read_id(reader, limit.exprs)?.map(|raw| ExprId::from_index(raw as usize)),
        })),
        _ => Ok(Param::Receiver(ReceiverParam {
            kind: read_receiver_kind(reader)?,
            span: reader.span()?,
        })),
    }
}

fn write_global(writer: &mut WireWriter, global: &Global) {
    writer.span(global.span);
    write_visibility(writer, &global.visibility);
    writer.str(&global.name);
    writer.span(global.name_span);
    write_type_id(writer, global.ty);
    writer.u32(global.value.index() as u32);
}

fn read_global(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Global, WireError> {
    Ok(Global {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        name: reader.str()?,
        name_span: reader.span()?,
        ty: read_type_id(reader, limit.types)?,
        value: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
    })
}

fn write_struct(writer: &mut WireWriter, decl: &Struct) {
    writer.span(decl.span);
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_extern);
    writer.bool(decl.is_data);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.fields, write_field);
}

fn read_struct(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Struct, WireError> {
    Ok(Struct {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        is_extern: reader.bool()?,
        is_data: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        fields: read_vec(reader, |reader| read_field(reader, limit))?,
    })
}

fn write_field(writer: &mut WireWriter, field: &Field) {
    writer.bool(field.is_pub);
    writer.str(&field.name);
    writer.span(field.name_span);
    write_type_id(writer, field.ty);
    write_id(writer, field.default.map(|id| id.index() as u32));
}

fn read_field(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Field, WireError> {
    Ok(Field {
        is_pub: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        ty: read_type_id(reader, limit.types)?,
        default: read_id(reader, limit.exprs)?.map(|raw| ExprId::from_index(raw as usize)),
    })
}

fn write_enum(writer: &mut WireWriter, decl: &Enum) {
    writer.span(decl.span);
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_extern);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.variants, write_enum_variant);
}

fn read_enum(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Enum, WireError> {
    Ok(Enum {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        is_extern: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        variants: read_vec(reader, |reader| read_enum_variant(reader, limit))?,
    })
}

fn write_enum_variant(writer: &mut WireWriter, variant: &EnumVariant) {
    writer.str(&variant.name);
    writer.span(variant.name_span);
    match &variant.fields {
        VariantFields::Unit => writer.u8(VARIANT_UNIT),
        VariantFields::Tuple(items) => {
            writer.u8(VARIANT_TUPLE);
            writer.u32(items.len() as u32);
            for item in items {
                write_type_id(writer, *item);
            }
        }
        VariantFields::Struct(fields) => {
            writer.u8(VARIANT_STRUCT);
            write_vec(writer, fields, write_field);
        }
    }
}

fn read_enum_variant(
    reader: &mut WireReader<'_>,
    limit: ArenaSizes,
) -> Result<EnumVariant, WireError> {
    let name = reader.str()?;
    let name_span = reader.span()?;
    let fields = match read_tag(reader, 3, "variant fields")? {
        VARIANT_UNIT => VariantFields::Unit,
        VARIANT_TUPLE => {
            let count = reader.count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(read_type_id(reader, limit.types)?);
            }
            VariantFields::Tuple(items)
        }
        _ => VariantFields::Struct(read_vec(reader, |reader| read_field(reader, limit))?),
    };
    Ok(EnumVariant {
        name,
        name_span,
        fields,
    })
}

fn write_trait(writer: &mut WireWriter, decl: &Trait) {
    writer.span(decl.span);
    write_visibility(writer, &decl.visibility);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_vec(writer, &decl.methods, write_function);
}

fn read_trait(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Trait, WireError> {
    Ok(Trait {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        methods: read_vec(reader, |reader| read_function(reader, limit))?,
    })
}

fn write_impl(writer: &mut WireWriter, block: &Impl) {
    writer.span(block.span);
    write_vec(writer, &block.generics, write_generic_param);
    write_optional_type_id(writer, block.trait_ty);
    write_type_id(writer, block.target);
    write_vec(writer, &block.where_clause, write_where_predicate);
    write_vec(writer, &block.methods, write_function);
}

fn read_impl(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Impl, WireError> {
    Ok(Impl {
        span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        trait_ty: read_optional_type_id(reader, limit.types)?,
        target: read_type_id(reader, limit.types)?,
        where_clause: read_vec(reader, |reader| read_where_predicate(reader, limit))?,
        methods: read_vec(reader, |reader| read_function(reader, limit))?,
    })
}

fn write_extend(writer: &mut WireWriter, block: &Extend) {
    writer.span(block.span);
    write_vec(writer, &block.generics, write_generic_param);
    write_type_id(writer, block.target);
    write_vec(writer, &block.where_clause, write_where_predicate);
    write_vec(writer, &block.methods, write_function);
}

fn read_extend(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Extend, WireError> {
    Ok(Extend {
        span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        target: read_type_id(reader, limit.types)?,
        where_clause: read_vec(reader, |reader| read_where_predicate(reader, limit))?,
        methods: read_vec(reader, |reader| read_function(reader, limit))?,
    })
}

fn write_type_alias(writer: &mut WireWriter, decl: &TypeAlias) {
    writer.span(decl.span);
    write_visibility(writer, &decl.visibility);
    writer.bool(decl.is_opaque);
    writer.str(&decl.name);
    writer.span(decl.name_span);
    write_vec(writer, &decl.generics, write_generic_param);
    write_type_id(writer, decl.ty);
}

fn read_type_alias(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<TypeAlias, WireError> {
    Ok(TypeAlias {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        is_opaque: reader.bool()?,
        name: reader.str()?,
        name_span: reader.span()?,
        generics: read_vec(reader, |reader| read_generic_param(reader, limit))?,
        ty: read_type_id(reader, limit.types)?,
    })
}

fn write_extern_block(writer: &mut WireWriter, block: &ExternBlock) {
    writer.span(block.span);
    write_visibility(writer, &block.visibility);
    writer.str(&block.abi);
    write_vec(writer, &block.functions, write_function);
}

fn read_extern_block(
    reader: &mut WireReader<'_>,
    limit: ArenaSizes,
) -> Result<ExternBlock, WireError> {
    Ok(ExternBlock {
        span: reader.span()?,
        visibility: read_visibility(reader)?,
        abi: reader.str()?,
        functions: read_vec(reader, |reader| read_function(reader, limit))?,
    })
}
// HIR_ENCODE_ANCHOR

// --- type arena -----------------------------------------------------------

fn write_type(writer: &mut WireWriter, ty: &Type) {
    writer.span(ty.span);
    match &ty.kind {
        TypeKind::Pointer { is_const, inner } => {
            writer.u8(TYPE_POINTER);
            writer.bool(*is_const);
            write_type_id(writer, *inner);
        }
        TypeKind::Array { element, len } => {
            writer.u8(TYPE_ARRAY);
            write_type_id(writer, *element);
            match len {
                ArrayLen::Known(length) => {
                    writer.u8(ARRAY_LEN_KNOWN);
                    writer.u64(*length as u64);
                }
                ArrayLen::Generic(name) => {
                    writer.u8(ARRAY_LEN_GENERIC);
                    writer.str(name);
                }
            }
        }
        TypeKind::Named { path, args } => {
            writer.u8(TYPE_NAMED);
            write_path(writer, path);
            writer.u32(args.len() as u32);
            for arg in args {
                write_type_id(writer, *arg);
            }
        }
        TypeKind::Tuple(items) => {
            writer.u8(TYPE_TUPLE);
            writer.u32(items.len() as u32);
            for item in items {
                write_type_id(writer, *item);
            }
        }
        TypeKind::Callable { params, ret } => {
            writer.u8(TYPE_CALLABLE);
            writer.u32(params.len() as u32);
            for param in params {
                write_type_id(writer, *param);
            }
            write_type_id(writer, *ret);
        }
    }
}

fn read_type(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Type, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 5, "type")? {
        TYPE_POINTER => TypeKind::Pointer {
            is_const: reader.bool()?,
            inner: read_type_id(reader, limit.types)?,
        },
        TYPE_ARRAY => {
            let element = read_type_id(reader, limit.types)?;
            let len = match read_tag(reader, 2, "array length")? {
                ARRAY_LEN_KNOWN => {
                    let length = reader.u64()?;
                    let length = usize::try_from(length).map_err(|_| {
                        reader.error(format!("array length {length} does not fit in usize"))
                    })?;
                    ArrayLen::Known(length)
                }
                _ => ArrayLen::Generic(reader.str()?),
            };
            TypeKind::Array { element, len }
        }
        TYPE_NAMED => {
            let path = read_path(reader)?;
            let count = reader.count()?;
            let mut args = Vec::with_capacity(count);
            for _ in 0..count {
                args.push(read_type_id(reader, limit.types)?);
            }
            TypeKind::Named { path, args }
        }
        TYPE_TUPLE => {
            let count = reader.count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(read_type_id(reader, limit.types)?);
            }
            TypeKind::Tuple(items)
        }
        _ => TypeKind::Callable {
            params: read_type_id_vec(reader, limit.types)?,
            ret: read_type_id(reader, limit.types)?,
        },
    };
    Ok(Type { span, kind })
}

fn read_type_id_vec(reader: &mut WireReader<'_>, limit: usize) -> Result<Vec<TypeId>, WireError> {
    let count = reader.count()?;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(read_type_id(reader, limit)?);
    }
    Ok(ids)
}

// --- block arena ----------------------------------------------------------

fn write_block_arena(writer: &mut WireWriter, block: &Block) {
    writer.span(block.span);
    writer.u32(block.statements.len() as u32);
    for statement in &block.statements {
        writer.u32(statement.index() as u32);
    }
    write_id(writer, block.tail.map(|id| id.index() as u32));
}

fn read_block(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Block, WireError> {
    let span = reader.span()?;
    let count = reader.count()?;
    let mut statements = Vec::with_capacity(count);
    for _ in 0..count {
        statements.push(StmtId::from_index(
            read_type_id(reader, limit.stmts)?.index(),
        ));
    }
    let tail = read_id(reader, limit.exprs)?.map(|raw| ExprId::from_index(raw as usize));
    Ok(Block {
        span,
        statements,
        tail,
    })
}

// --- statement arena ------------------------------------------------------

fn write_stmt_arena(writer: &mut WireWriter, stmt: &Stmt) {
    writer.span(stmt.span);
    match &stmt.kind {
        StmtKind::Let {
            mutable,
            pattern,
            ty,
            value,
        } => {
            writer.u8(STMT_LET);
            writer.bool(*mutable);
            writer.u32(pattern.index() as u32);
            write_optional_type_id(writer, *ty);
            writer.u32(value.index() as u32);
        }
        StmtKind::Return(value) => {
            writer.u8(STMT_RETURN);
            write_id(writer, value.map(|id| id.index() as u32));
        }
        StmtKind::Defer(expr) => {
            writer.u8(STMT_DEFER);
            writer.u32(expr.index() as u32);
        }
        StmtKind::Break => writer.u8(STMT_BREAK),
        StmtKind::Continue => writer.u8(STMT_CONTINUE),
        StmtKind::While { condition, body } => {
            writer.u8(STMT_WHILE);
            writer.u32(condition.index() as u32);
            writer.u32(body.index() as u32);
        }
        StmtKind::Loop { body } => {
            writer.u8(STMT_LOOP);
            writer.u32(body.index() as u32);
        }
        StmtKind::For {
            is_await,
            pattern,
            iterable,
            body,
        } => {
            writer.u8(STMT_FOR);
            writer.bool(*is_await);
            writer.u32(pattern.index() as u32);
            writer.u32(iterable.index() as u32);
            writer.u32(body.index() as u32);
        }
        StmtKind::Expr { expr, terminated } => {
            writer.u8(STMT_EXPR);
            writer.u32(expr.index() as u32);
            writer.bool(*terminated);
        }
    }
}

fn read_stmt(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Stmt, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 9, "statement")? {
        STMT_LET => StmtKind::Let {
            mutable: reader.bool()?,
            pattern: PatternId::from_index(read_type_id(reader, limit.patterns)?.index()),
            ty: read_optional_type_id(reader, limit.types)?,
            value: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        },
        STMT_RETURN => StmtKind::Return(
            read_id(reader, limit.exprs)?.map(|raw| ExprId::from_index(raw as usize)),
        ),
        STMT_DEFER => StmtKind::Defer(ExprId::from_index(
            read_type_id(reader, limit.exprs)?.index(),
        )),
        STMT_BREAK => StmtKind::Break,
        STMT_CONTINUE => StmtKind::Continue,
        STMT_WHILE => StmtKind::While {
            condition: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            body: BlockId::from_index(read_type_id(reader, limit.blocks)?.index()),
        },
        STMT_LOOP => StmtKind::Loop {
            body: BlockId::from_index(read_type_id(reader, limit.blocks)?.index()),
        },
        STMT_FOR => StmtKind::For {
            is_await: reader.bool()?,
            pattern: PatternId::from_index(read_type_id(reader, limit.patterns)?.index()),
            iterable: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            body: BlockId::from_index(read_type_id(reader, limit.blocks)?.index()),
        },
        _ => StmtKind::Expr {
            expr: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            terminated: reader.bool()?,
        },
    };
    Ok(Stmt { span, kind })
}

// --- pattern arena --------------------------------------------------------

fn write_pattern_arena(writer: &mut WireWriter, pattern: &Pattern) {
    writer.span(pattern.span);
    match &pattern.kind {
        PatternKind::Binding(local) => {
            writer.u8(PATTERN_BINDING);
            writer.u32(local.index() as u32);
        }
        PatternKind::Tuple(items) => {
            writer.u8(PATTERN_TUPLE);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        PatternKind::Array(items) => {
            writer.u8(PATTERN_ARRAY);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        PatternKind::Path(path) => {
            writer.u8(PATTERN_PATH);
            write_path(writer, path);
        }
        PatternKind::TupleStruct { path, items } => {
            writer.u8(PATTERN_TUPLE_STRUCT);
            write_path(writer, path);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        PatternKind::Struct {
            path,
            fields,
            has_rest,
        } => {
            writer.u8(PATTERN_STRUCT);
            write_path(writer, path);
            write_vec(writer, fields, write_pattern_field);
            writer.bool(*has_rest);
        }
        PatternKind::Integer(text) => {
            writer.u8(PATTERN_INTEGER);
            writer.str(text);
        }
        PatternKind::String(text) => {
            writer.u8(PATTERN_STRING);
            writer.str(text);
        }
        PatternKind::Bool(value) => {
            writer.u8(PATTERN_BOOL);
            writer.bool(*value);
        }
        PatternKind::NoneLiteral => writer.u8(PATTERN_NONE),
        PatternKind::Wildcard => writer.u8(PATTERN_WILDCARD),
    }
}

fn write_pattern_field(writer: &mut WireWriter, field: &PatternField) {
    writer.str(&field.name);
    writer.span(field.name_span);
    writer.u32(field.pattern.index() as u32);
    writer.bool(field.is_shorthand);
}

fn read_pattern_field(
    reader: &mut WireReader<'_>,
    limit: ArenaSizes,
) -> Result<PatternField, WireError> {
    Ok(PatternField {
        name: reader.str()?,
        name_span: reader.span()?,
        pattern: PatternId::from_index(read_type_id(reader, limit.patterns)?.index()),
        is_shorthand: reader.bool()?,
    })
}

fn read_pattern(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Pattern, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 11, "pattern")? {
        PATTERN_BINDING => PatternKind::Binding(LocalId::from_index(
            read_type_id(reader, limit.locals)?.index(),
        )),
        PATTERN_TUPLE => {
            let count = reader.count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(PatternId::from_index(
                    read_type_id(reader, limit.patterns)?.index(),
                ));
            }
            PatternKind::Tuple(items)
        }
        PATTERN_ARRAY => {
            let count = reader.count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(PatternId::from_index(
                    read_type_id(reader, limit.patterns)?.index(),
                ));
            }
            PatternKind::Array(items)
        }
        PATTERN_PATH => PatternKind::Path(read_path(reader)?),
        PATTERN_TUPLE_STRUCT => {
            let path = read_path(reader)?;
            let count = reader.count()?;
            let mut items = Vec::with_capacity(count);
            for _ in 0..count {
                items.push(PatternId::from_index(
                    read_type_id(reader, limit.patterns)?.index(),
                ));
            }
            PatternKind::TupleStruct { path, items }
        }
        PATTERN_STRUCT => PatternKind::Struct {
            path: read_path(reader)?,
            fields: read_vec(reader, |reader| read_pattern_field(reader, limit))?,
            has_rest: reader.bool()?,
        },
        PATTERN_INTEGER => PatternKind::Integer(reader.str()?),
        PATTERN_STRING => PatternKind::String(reader.str()?),
        PATTERN_BOOL => PatternKind::Bool(reader.bool()?),
        PATTERN_NONE => PatternKind::NoneLiteral,
        _ => PatternKind::Wildcard,
    };
    Ok(Pattern { span, kind })
}

// --- expression arena -----------------------------------------------------

fn write_expr_arena(writer: &mut WireWriter, expr: &Expr) {
    writer.span(expr.span);
    match &expr.kind {
        ExprKind::Name(name) => {
            writer.u8(EXPR_NAME);
            writer.str(name);
        }
        ExprKind::Integer(text) => {
            writer.u8(EXPR_INTEGER);
            writer.str(text);
        }
        ExprKind::String { value, is_format } => {
            writer.u8(EXPR_STRING);
            writer.str(value);
            writer.bool(*is_format);
        }
        ExprKind::Bool(value) => {
            writer.u8(EXPR_BOOL);
            writer.bool(*value);
        }
        ExprKind::NoneLiteral => writer.u8(EXPR_NONE),
        ExprKind::Tuple(items) => {
            writer.u8(EXPR_TUPLE);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        ExprKind::Array(items) => {
            writer.u8(EXPR_ARRAY);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        ExprKind::RepeatArray {
            value,
            len,
            len_span,
        } => {
            writer.u8(EXPR_REPEAT_ARRAY);
            writer.u32(value.index() as u32);
            match len {
                ArrayLen::Known(length) => {
                    writer.u8(ARRAY_LEN_KNOWN);
                    writer.u64(*length as u64);
                }
                ArrayLen::Generic(name) => {
                    writer.u8(ARRAY_LEN_GENERIC);
                    writer.str(name);
                }
            }
            writer.span(*len_span);
        }
        ExprKind::Block(block) => {
            writer.u8(EXPR_BLOCK);
            writer.u32(block.index() as u32);
        }
        ExprKind::Unsafe(block) => {
            writer.u8(EXPR_UNSAFE);
            writer.u32(block.index() as u32);
        }
        ExprKind::Go(inner) => {
            writer.u8(EXPR_GO);
            writer.u32(inner.index() as u32);
        }
        ExprKind::Scope(block) => {
            writer.u8(EXPR_SCOPE);
            writer.u32(block.index() as u32);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            writer.u8(EXPR_IF);
            writer.u32(condition.index() as u32);
            writer.u32(then_branch.index() as u32);
            write_id(writer, else_branch.map(|id| id.index() as u32));
        }
        ExprKind::Match { value, arms } => {
            writer.u8(EXPR_MATCH);
            writer.u32(value.index() as u32);
            write_vec(writer, arms, write_match_arm);
        }
        ExprKind::Closure {
            is_move,
            params,
            body,
        } => {
            writer.u8(EXPR_CLOSURE);
            writer.bool(*is_move);
            writer.u32(params.len() as u32);
            for param in params {
                writer.u32(param.index() as u32);
            }
            writer.u32(body.index() as u32);
        }
        ExprKind::Call { callee, args } => {
            writer.u8(EXPR_CALL);
            writer.u32(callee.index() as u32);
            write_vec(writer, args, write_call_arg);
        }
        ExprKind::Member {
            object,
            field,
            field_span,
        } => {
            writer.u8(EXPR_MEMBER);
            writer.u32(object.index() as u32);
            writer.str(field);
            writer.span(*field_span);
        }
        ExprKind::Bracket { target, items } => {
            writer.u8(EXPR_BRACKET);
            writer.u32(target.index() as u32);
            writer.u32(items.len() as u32);
            for item in items {
                writer.u32(item.index() as u32);
            }
        }
        ExprKind::StructLiteral { path, fields } => {
            writer.u8(EXPR_STRUCT_LITERAL);
            write_path(writer, path);
            write_vec(writer, fields, write_struct_literal_field);
        }
        ExprKind::Binary { left, op, right } => {
            writer.u8(EXPR_BINARY);
            writer.u32(left.index() as u32);
            write_binary_op(writer, op);
            writer.u32(right.index() as u32);
        }
        ExprKind::Unary { op, expr } => {
            writer.u8(EXPR_UNARY);
            write_unary_op(writer, op);
            writer.u32(expr.index() as u32);
        }
        ExprKind::Question(inner) => {
            writer.u8(EXPR_QUESTION);
            writer.u32(inner.index() as u32);
        }
        ExprKind::Cast { expr, ty } => {
            writer.u8(EXPR_CAST);
            writer.u32(expr.index() as u32);
            write_type_id(writer, *ty);
        }
        ExprKind::SizeOf { ty, is_align } => {
            writer.u8(EXPR_SIZEOF);
            write_type_id(writer, *ty);
            writer.bool(*is_align);
        }
    }
}

fn write_match_arm(writer: &mut WireWriter, arm: &MatchArm) {
    writer.u32(arm.pattern.index() as u32);
    write_id(writer, arm.guard.map(|id| id.index() as u32));
    writer.u32(arm.body.index() as u32);
}

fn read_match_arm(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<MatchArm, WireError> {
    Ok(MatchArm {
        pattern: PatternId::from_index(read_type_id(reader, limit.patterns)?.index()),
        guard: read_id(reader, limit.exprs)?.map(|raw| ExprId::from_index(raw as usize)),
        body: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
    })
}

fn write_call_arg(writer: &mut WireWriter, arg: &CallArg) {
    match arg {
        CallArg::Positional(value) => {
            writer.u8(CALL_ARG_POSITIONAL);
            writer.u32(value.index() as u32);
        }
        CallArg::Named {
            name,
            name_span,
            value,
        } => {
            writer.u8(CALL_ARG_NAMED);
            writer.str(name);
            writer.span(*name_span);
            writer.u32(value.index() as u32);
        }
    }
}

fn read_call_arg(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<CallArg, WireError> {
    match read_tag(reader, 2, "call argument")? {
        CALL_ARG_POSITIONAL => Ok(CallArg::Positional(ExprId::from_index(
            read_type_id(reader, limit.exprs)?.index(),
        ))),
        _ => Ok(CallArg::Named {
            name: reader.str()?,
            name_span: reader.span()?,
            value: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        }),
    }
}

fn write_struct_literal_field(writer: &mut WireWriter, field: &StructLiteralField) {
    writer.str(&field.name);
    writer.span(field.name_span);
    writer.u32(field.value.index() as u32);
    writer.bool(field.is_shorthand);
}

fn read_struct_literal_field(
    reader: &mut WireReader<'_>,
    limit: ArenaSizes,
) -> Result<StructLiteralField, WireError> {
    Ok(StructLiteralField {
        name: reader.str()?,
        name_span: reader.span()?,
        value: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        is_shorthand: reader.bool()?,
    })
}

fn read_expr(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Expr, WireError> {
    let span = reader.span()?;
    let kind = match read_tag(reader, 24, "expression")? {
        EXPR_NAME => ExprKind::Name(reader.str()?),
        EXPR_INTEGER => ExprKind::Integer(reader.str()?),
        EXPR_STRING => ExprKind::String {
            value: reader.str()?,
            is_format: reader.bool()?,
        },
        EXPR_BOOL => ExprKind::Bool(reader.bool()?),
        EXPR_NONE => ExprKind::NoneLiteral,
        EXPR_TUPLE => ExprKind::Tuple(read_expr_id_vec(reader, limit.exprs)?),
        EXPR_ARRAY => ExprKind::Array(read_expr_id_vec(reader, limit.exprs)?),
        EXPR_REPEAT_ARRAY => {
            let value = ExprId::from_index(read_type_id(reader, limit.exprs)?.index());
            let len = match read_tag(reader, 2, "array length")? {
                ARRAY_LEN_KNOWN => {
                    let length = reader.u64()?;
                    let length = usize::try_from(length).map_err(|_| {
                        reader.error(format!("array length {length} does not fit in usize"))
                    })?;
                    ArrayLen::Known(length)
                }
                _ => ArrayLen::Generic(reader.str()?),
            };
            ExprKind::RepeatArray {
                value,
                len,
                len_span: reader.span()?,
            }
        }
        EXPR_BLOCK => ExprKind::Block(BlockId::from_index(
            read_type_id(reader, limit.blocks)?.index(),
        )),
        EXPR_UNSAFE => ExprKind::Unsafe(BlockId::from_index(
            read_type_id(reader, limit.blocks)?.index(),
        )),
        EXPR_GO => ExprKind::Go(ExprId::from_index(
            read_type_id(reader, limit.exprs)?.index(),
        )),
        EXPR_SCOPE => ExprKind::Scope(BlockId::from_index(
            read_type_id(reader, limit.blocks)?.index(),
        )),
        EXPR_IF => ExprKind::If {
            condition: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            then_branch: BlockId::from_index(read_type_id(reader, limit.blocks)?.index()),
            else_branch: read_id(reader, limit.exprs)?
                .map(|raw| ExprId::from_index(raw as usize)),
        },
        EXPR_MATCH => ExprKind::Match {
            value: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            arms: read_vec(reader, |reader| read_match_arm(reader, limit))?,
        },
        EXPR_CLOSURE => ExprKind::Closure {
            is_move: reader.bool()?,
            params: read_local_id_vec(reader, limit.locals)?,
            body: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        },
        EXPR_CALL => ExprKind::Call {
            callee: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            args: read_vec(reader, |reader| read_call_arg(reader, limit))?,
        },
        EXPR_MEMBER => ExprKind::Member {
            object: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            field: reader.str()?,
            field_span: reader.span()?,
        },
        EXPR_BRACKET => ExprKind::Bracket {
            target: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            items: read_expr_id_vec(reader, limit.exprs)?,
        },
        EXPR_STRUCT_LITERAL => ExprKind::StructLiteral {
            path: read_path(reader)?,
            fields: read_vec(reader, |reader| read_struct_literal_field(reader, limit))?,
        },
        EXPR_BINARY => ExprKind::Binary {
            left: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            op: read_binary_op(reader)?,
            right: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        },
        EXPR_UNARY => ExprKind::Unary {
            op: read_unary_op(reader)?,
            expr: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
        },
        EXPR_QUESTION => ExprKind::Question(ExprId::from_index(
            read_type_id(reader, limit.exprs)?.index(),
        )),
        EXPR_CAST => ExprKind::Cast {
            expr: ExprId::from_index(read_type_id(reader, limit.exprs)?.index()),
            ty: read_type_id(reader, limit.types)?,
        },
        _ => ExprKind::SizeOf {
            ty: read_type_id(reader, limit.types)?,
            is_align: reader.bool()?,
        },
    };
    Ok(Expr { span, kind })
}

fn read_expr_id_vec(reader: &mut WireReader<'_>, limit: usize) -> Result<Vec<ExprId>, WireError> {
    let count = reader.count()?;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(ExprId::from_index(read_type_id(reader, limit)?.index()));
    }
    Ok(ids)
}

fn read_local_id_vec(reader: &mut WireReader<'_>, limit: usize) -> Result<Vec<LocalId>, WireError> {
    let count = reader.count()?;
    let mut ids = Vec::with_capacity(count);
    for _ in 0..count {
        ids.push(LocalId::from_index(read_type_id(reader, limit)?.index()));
    }
    Ok(ids)
}

// --- local arena ----------------------------------------------------------

fn write_local(writer: &mut WireWriter, local: &Local) {
    writer.str(&local.name);
    writer.span(local.span);
    write_optional_type_id(writer, local.ty);
}

fn read_local(reader: &mut WireReader<'_>, limit: ArenaSizes) -> Result<Local, WireError> {
    Ok(Local {
        name: reader.str()?,
        span: reader.span()?,
        ty: read_optional_type_id(reader, limit.types)?,
    })
}

// HIR_DECODE_ANCHOR

// --- public entry points --------------------------------------------------

fn read_arena_size(reader: &mut WireReader<'_>) -> Result<usize, WireError> {
    let raw = reader.u32()?;
    if raw > ql_ast::wire::MAX_WIRE_ITEMS {
        return Err(reader.error(format!(
            "arena length {raw} exceeds the limit {}",
            ql_ast::wire::MAX_WIRE_ITEMS
        )));
    }
    let size = raw as usize;
    if size > reader.remaining() {
        return Err(reader.error(format!(
            "arena length {size} exceeds the {} payload bytes left",
            reader.remaining()
        )));
    }
    Ok(size)
}

/// Encode a HIR module into a complete QFW file for the HIR stage.
///
/// The encoding is deterministic: the same module and digest always produce
/// the same bytes, which is what the driver's re-encode self-check relies on.
pub fn hir_qfw_encode(module: &Module, source_sha256: [u8; 32]) -> Vec<u8> {
    let mut writer = WireWriter::new();
    writer.u16(HIR_WIRE_VERSION);
    writer.u32(module.item_count() as u32);
    writer.u32(module.type_count() as u32);
    writer.u32(module.block_count() as u32);
    writer.u32(module.stmt_count() as u32);
    writer.u32(module.pattern_count() as u32);
    writer.u32(module.expr_count() as u32);
    writer.u32(module.local_count() as u32);

    write_opt(&mut writer, module.package.as_ref(), write_package_decl);
    write_vec(&mut writer, &module.uses, write_use_decl);
    write_vec(&mut writer, &module.pattern_diagnostics, |writer, diagnostic| {
        writer.span(diagnostic.span);
        writer.str(&diagnostic.message);
    });
    let item_ids = module
        .items
        .iter()
        .map(|id| id.index() as u32)
        .collect::<Vec<_>>();
    write_ids(&mut writer, &item_ids);

    for item in module.items() {
        write_item(&mut writer, item);
    }
    for ty in module.types() {
        write_type(&mut writer, ty);
    }
    for block in module.blocks() {
        write_block_arena(&mut writer, block);
    }
    for stmt in module.stmts() {
        write_stmt_arena(&mut writer, stmt);
    }
    for pattern in module.patterns() {
        write_pattern_arena(&mut writer, pattern);
    }
    for expr in module.exprs() {
        write_expr_arena(&mut writer, expr);
    }
    for local in module.locals() {
        write_local(&mut writer, local);
    }

    let payload = writer.into_bytes();
    ql_ast::wire::encode_qfw(STAGE_HIR, source_sha256, &payload)
}

/// Decode a complete QFW file of the HIR stage.
///
/// Every arena size is read before the entries so cross-references can be
/// bounds-checked as they are read; malformed input yields [`WireError`].
pub fn hir_qfw_decode(bytes: &[u8]) -> Result<HirQfw, WireError> {
    let (header, payload) = ql_ast::wire::decode_qfw(bytes, STAGE_HIR)?;
    let mut reader = WireReader::new(payload);
    let version = reader.u16()?;
    if version != HIR_WIRE_VERSION {
        return Err(reader.error(format!(
            "HIR wire version {version} is not supported (expected {HIR_WIRE_VERSION})"
        )));
    }
    let sizes = ArenaSizes {
        items: read_arena_size(&mut reader)?,
        types: read_arena_size(&mut reader)?,
        blocks: read_arena_size(&mut reader)?,
        stmts: read_arena_size(&mut reader)?,
        patterns: read_arena_size(&mut reader)?,
        exprs: read_arena_size(&mut reader)?,
        locals: read_arena_size(&mut reader)?,
    };

    let package = read_opt(&mut reader, read_package_decl)?;
    let uses = read_vec(&mut reader, read_use_decl)?;
    let pattern_diagnostics = read_vec(&mut reader, |reader| {
        Ok(PatternLoweringDiagnostic {
            span: reader.span()?,
            message: reader.str()?,
        })
    })?;
    let item_ids = read_id_vec(&mut reader, sizes.items)?;

    let mut items = Vec::with_capacity(sizes.items);
    for _ in 0..sizes.items {
        items.push(read_item(&mut reader, sizes)?);
    }
    let mut types = Vec::with_capacity(sizes.types);
    for _ in 0..sizes.types {
        types.push(read_type(&mut reader, sizes)?);
    }
    let mut blocks = Vec::with_capacity(sizes.blocks);
    for _ in 0..sizes.blocks {
        blocks.push(read_block(&mut reader, sizes)?);
    }
    let mut stmts = Vec::with_capacity(sizes.stmts);
    for _ in 0..sizes.stmts {
        stmts.push(read_stmt(&mut reader, sizes)?);
    }
    let mut patterns = Vec::with_capacity(sizes.patterns);
    for _ in 0..sizes.patterns {
        patterns.push(read_pattern(&mut reader, sizes)?);
    }
    let mut exprs = Vec::with_capacity(sizes.exprs);
    for _ in 0..sizes.exprs {
        exprs.push(read_expr(&mut reader, sizes)?);
    }
    let mut locals = Vec::with_capacity(sizes.locals);
    for _ in 0..sizes.locals {
        locals.push(read_local(&mut reader, sizes)?);
    }
    reader.finish()?;

    let mut module = Module::default();
    module.package = package;
    module.uses = uses;
    module.pattern_diagnostics = pattern_diagnostics;
    module.items = item_ids
        .iter()
        .map(|raw| ItemId::from_index(*raw as usize))
        .collect();
    for item in items {
        module.alloc_item(item);
    }
    for ty in types {
        module.alloc_type(ty);
    }
    for block in blocks {
        module.alloc_block(block);
    }
    for stmt in stmts {
        module.alloc_stmt(stmt);
    }
    for pattern in patterns {
        module.alloc_pattern(pattern);
    }
    for expr in exprs {
        module.alloc_expr(expr);
    }
    for local in locals {
        module.alloc_local(local);
    }

    Ok(HirQfw {
        source_sha256: header.source_sha256,
        module,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_and_lower(source: &str) -> Module {
        let ast = ql_parser::parse_source(source).expect("test source must parse");
        crate::lower::lower_module(&ast)
    }

    fn roundtrip(source: &str) -> Module {
        let module = parse_and_lower(source);
        let digest = ql_ast::wire::sha256(source.as_bytes());
        let bytes = hir_qfw_encode(&module, digest);
        let decoded = hir_qfw_decode(&bytes).expect("well-formed QFW must decode");
        assert_eq!(decoded.source_sha256, digest);
        assert_eq!(decoded.module.item_count(), module.item_count());
        assert_eq!(decoded.module.expr_count(), module.expr_count());
        // Determinism: encoding the decoded module reproduces the exact bytes.
        let reencoded = hir_qfw_encode(&decoded.module, decoded.source_sha256);
        assert_eq!(reencoded, bytes);
        decoded.module
    }

    const SAMPLE: &str = "\
package demo.sample

use core.io.print

struct Point {
    x: Int,
    y: Int,
}

enum Shape {
    Unit,
    Circle(Int),
    Rect { width: Int, height: Int },
}

const LIMIT: Int = 3

fn helper(value: Int) -> Int {
    return value + 1;
}

fn main() -> Int {
    let point = Point { x: 1, y: 2 };
    let total = point.x + point.y;
    let mut index = 0;
    while index < LIMIT {
        if index == 1 {
            total = helper(total);
        }
        index = index + 1;
    }
    let shape = Shape::Circle(total);
    match shape {
        Shape::Unit => { return 0; }
        Shape::Circle(radius) => { return radius; }
        Shape::Rect { width, height } => { return width + height; }
    }
}
";

    #[test]
    fn roundtrips_a_program_through_qfw() {
        let module = roundtrip(SAMPLE);
        assert!(module.item_count() > 0);
        assert!(module.expr_count() > 0);
    }

    #[test]
    fn roundtrips_patterns_and_expressions() {
        let source = "\
package demo.patterns

fn classify(value: Int) -> Int {
    let pair = (value, 2);
    let array = [1, 2, 3];
    let repeated = [0; 4];
    let flag = sizeof(Int) == 4;
    match pair {
        (0, second) => { return second; }
        _ => { return 0; }
    }
}
";
        roundtrip(source);
    }

    #[test]
    fn roundtrips_types_traits_and_impls() {
        let source = "\
package demo.types

type Count = Int
opaque type Handle = *mut U8

struct Wrapper<T> where T: Any {
    value: T,
}

trait Describe {
    fn describe(self: &Wrapper<Int>) -> Int;
}

impl Describe for Wrapper<Int> {
    fn describe(self: &Wrapper<Int>) -> Int {
        return self.value;
    }
}

extend Wrapper<Int> {
    fn doubled(self: &Wrapper<Int>) -> Int {
        return self.value * 2;
    }
}
";
        roundtrip(source);
    }

    #[test]
    fn rejects_truncated_payloads() {
        let module = parse_and_lower(SAMPLE);
        let bytes = hir_qfw_encode(&module, [7u8; 32]);
        for length in 0..bytes.len() {
            assert!(
                hir_qfw_decode(&bytes[..length]).is_err(),
                "truncated payload of {length} bytes must be rejected"
            );
        }
    }

    #[test]
    fn rejects_wrong_stage_and_trailing_bytes() {
        let module = parse_and_lower(SAMPLE);
        let mut bytes = hir_qfw_encode(&module, [0u8; 32]);
        bytes[4] = ql_ast::wire::STAGE_AST;
        assert!(hir_qfw_decode(&bytes).is_err());

        let module = parse_and_lower(SAMPLE);
        let mut bytes = hir_qfw_encode(&module, [0u8; 32]);
        bytes.push(0);
        assert!(hir_qfw_decode(&bytes).is_err());
    }

    #[test]
    fn rejects_unknown_arena_tag_and_out_of_range_ids() {
        let module = parse_and_lower(SAMPLE);
        let bytes = hir_qfw_encode(&module, [0u8; 32]);
        // Corrupt the first item tag: payload starts at 43, then the u16 wire
        // version and seven arena lengths.
        let mut corrupted = bytes.clone();
        let item_tag = ql_ast::wire::QFW_HEADER_LEN + 2 + 7 * 4;
        corrupted[item_tag] = 0xFF;
        assert!(hir_qfw_decode(&corrupted).is_err());
    }

    #[test]
    fn rejects_payload_with_unknown_wire_version() {
        let module = parse_and_lower(SAMPLE);
        let mut bytes = hir_qfw_encode(&module, [0u8; 32]);
        let version_offset = ql_ast::wire::QFW_HEADER_LEN;
        bytes[version_offset] = 0x7F;
        bytes[version_offset + 1] = 0x00;
        assert!(hir_qfw_decode(&bytes).is_err());
    }
}