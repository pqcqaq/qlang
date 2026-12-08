use ql_ast::{
    EnumDecl, ExtendBlock, ExternBlock, FunctionDecl, GenericParam, GlobalDecl, ImplBlock, Param,
    ReceiverKind, StructDecl, TraitDecl, TypeAliasDecl, VariantFields, Visibility, WherePredicate,
};

use crate::exprs::{format_expr, format_ident, format_path};
use crate::stmts::format_block;
use crate::text::write_indent;
use crate::trivia::Trivia;
use crate::types::format_type;

pub(crate) fn format_global(
    keyword: &str,
    global: &GlobalDecl,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&global.visibility, out);
    out.push_str(keyword);
    out.push(' ');
    format_ident(&global.name, out);
    out.push_str(": ");
    format_type(&global.ty, out);
    out.push_str(" = ");
    format_expr(&global.value, indent, trivia, out);
}

pub(crate) fn format_struct(
    struct_decl: &StructDecl,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&struct_decl.visibility, out);
    if struct_decl.is_extern {
        out.push_str("extern ");
    }
    if struct_decl.is_data {
        out.push_str("data ");
    }
    out.push_str("struct ");
    format_ident(&struct_decl.name, out);
    format_generic_params(&struct_decl.generics, out);
    out.push_str(" {\n");
    for field in &struct_decl.fields {
        trivia.emit_before(field.name_span.start, indent + 1, out);
        write_indent(indent + 1, out);
        if !field.is_pub {
            out.push_str("opaque ");
        }
        format_ident(&field.name, out);
        out.push_str(": ");
        format_type(&field.ty, out);
        if let Some(default) = &field.default {
            out.push_str(" = ");
            format_expr(default, indent + 1, trivia, out);
        }
        out.push_str(",\n");
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_enum(
    enum_decl: &EnumDecl,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&enum_decl.visibility, out);
    if enum_decl.is_extern {
        out.push_str("extern ");
    }
    out.push_str("enum ");
    format_ident(&enum_decl.name, out);
    format_generic_params(&enum_decl.generics, out);
    out.push_str(" {\n");
    for variant in &enum_decl.variants {
        trivia.emit_before(variant.name_span.start, indent + 1, out);
        write_indent(indent + 1, out);
        format_ident(&variant.name, out);
        match &variant.fields {
            VariantFields::Unit => {}
            VariantFields::Tuple(types) => {
                out.push('(');
                for (idx, ty) in types.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    format_type(ty, out);
                }
                out.push(')');
            }
            VariantFields::Struct(fields) => {
                out.push_str(" {\n");
                for field in fields {
                    trivia.emit_before(field.name_span.start, indent + 2, out);
                    write_indent(indent + 2, out);
                    if !field.is_pub {
                        out.push_str("opaque ");
                    }
                    format_ident(&field.name, out);
                    out.push_str(": ");
                    format_type(&field.ty, out);
                    if let Some(default) = &field.default {
                        out.push_str(" = ");
                        format_expr(default, indent + 2, trivia, out);
                    }
                    out.push_str(",\n");
                }
                write_indent(indent + 1, out);
                out.push('}');
            }
        }
        out.push_str(",\n");
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_trait(
    trait_decl: &TraitDecl,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&trait_decl.visibility, out);
    out.push_str("trait ");
    format_ident(&trait_decl.name, out);
    format_generic_params(&trait_decl.generics, out);
    out.push_str(" {\n");
    for method in &trait_decl.methods {
        trivia.emit_before(method.span.start, indent + 1, out);
        format_function(method, indent + 1, false, trivia, out);
        out.push('\n');
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_impl(
    impl_block: &ImplBlock,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    out.push_str("impl");
    format_generic_params(&impl_block.generics, out);
    out.push(' ');
    if let Some(trait_ty) = &impl_block.trait_ty {
        format_type(trait_ty, out);
        out.push_str(" for ");
    }
    format_type(&impl_block.target, out);
    format_where_clause(&impl_block.where_clause, indent, out);
    if impl_block.where_clause.is_empty() {
        out.push_str(" {\n");
    } else {
        write_indent(indent, out);
        out.push_str("{\n");
    }
    for (idx, method) in impl_block.methods.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        trivia.emit_before(method.span.start, indent + 1, out);
        format_function(method, indent + 1, false, trivia, out);
        out.push('\n');
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_extend(
    extend_block: &ExtendBlock,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    out.push_str("extend");
    format_generic_params(&extend_block.generics, out);
    out.push(' ');
    format_type(&extend_block.target, out);
    format_where_clause(&extend_block.where_clause, indent, out);
    if extend_block.where_clause.is_empty() {
        out.push_str(" {\n");
    } else {
        write_indent(indent, out);
        out.push_str("{\n");
    }
    for (idx, method) in extend_block.methods.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        trivia.emit_before(method.span.start, indent + 1, out);
        format_function(method, indent + 1, false, trivia, out);
        out.push('\n');
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_type_alias(
    type_alias: &TypeAliasDecl,
    indent: usize,
    _trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&type_alias.visibility, out);
    if type_alias.is_opaque {
        out.push_str("opaque ");
    }
    out.push_str("type ");
    format_ident(&type_alias.name, out);
    format_generic_params(&type_alias.generics, out);
    out.push_str(" = ");
    format_type(&type_alias.ty, out);
}

pub(crate) fn format_extern_block(
    extern_block: &ExternBlock,
    indent: usize,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    format_visibility(&extern_block.visibility, out);
    out.push_str("extern ");
    out.push('"');
    out.push_str(&extern_block.abi);
    out.push('"');
    out.push_str(" {\n");
    for function in &extern_block.functions {
        trivia.emit_before(function.span.start, indent + 1, out);
        format_function(function, indent + 1, false, trivia, out);
        out.push('\n');
    }
    write_indent(indent, out);
    out.push('}');
}

pub(crate) fn format_function(
    function: &FunctionDecl,
    indent: usize,
    show_abi: bool,
    trivia: &mut Trivia,
    out: &mut String,
) {
    write_indent(indent, out);
    if show_abi && let Some(abi) = &function.abi {
        out.push_str("extern ");
        out.push('"');
        out.push_str(abi);
        out.push('"');
        out.push(' ');
    }
    format_visibility(&function.visibility, out);
    if function.is_unsafe {
        out.push_str("unsafe ");
    }
    if function.is_async {
        out.push_str("async ");
    }
    out.push_str("fn ");
    format_ident(&function.name, out);
    format_generic_params(&function.generics, out);
    out.push('(');
    for (idx, param) in function.params.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        match param {
            Param::Regular {
                name,
                is_borrow,
                ty,
                default,
                ..
            } => {
                format_ident(name, out);
                out.push_str(": ");
                if *is_borrow {
                    out.push('&');
                }
                format_type(ty, out);
                if let Some(default) = default {
                    out.push_str(" = ");
                    format_expr(default, indent, trivia, out);
                }
            }
            Param::Receiver { kind, .. } => match kind {
                ReceiverKind::ReadOnly => out.push_str("self"),
                ReceiverKind::Mutable => out.push_str("var self"),
                ReceiverKind::Move => out.push_str("move self"),
                ReceiverKind::Exclusive => out.push_str("&mut self"),
ReceiverKind::Shared => out.push_str("&self"),
            },
        }
    }
    out.push(')');
    if let Some(ty) = &function.return_type {
        out.push_str(" -> ");
        format_type(ty, out);
    }
    format_where_clause(&function.where_clause, indent, out);
    if let Some(body) = &function.body {
        if function.where_clause.is_empty() {
            out.push(' ');
        } else {
            write_indent(indent, out);
        }
        format_block(body, indent, trivia, out);
    }
}

fn format_generic_params(params: &[GenericParam], out: &mut String) {
    if params.is_empty() {
        return;
    }

    out.push('[');
    for (idx, param) in params.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        format_ident(&param.name, out);
        if !param.bounds.is_empty() {
            out.push_str(": ");
            for (bound_idx, bound) in param.bounds.iter().enumerate() {
                if bound_idx > 0 {
                    out.push_str(" + ");
                }
                format_path(bound, out);
            }
        }
    }
    out.push(']');
}

fn format_where_clause(predicates: &[WherePredicate], indent: usize, out: &mut String) {
    if predicates.is_empty() {
        return;
    }

    out.push('\n');
    write_indent(indent, out);
    out.push_str("where\n");
    for (idx, predicate) in predicates.iter().enumerate() {
        write_indent(indent + 1, out);
        format_type(&predicate.target, out);
        out.push_str(": ");
        for (bound_idx, bound) in predicate.bounds.iter().enumerate() {
            if bound_idx > 0 {
                out.push_str(" + ");
            }
            format_path(bound, out);
        }
        if idx + 1 != predicates.len() {
            out.push_str(",\n");
        } else {
            out.push('\n');
        }
    }
}

fn format_visibility(visibility: &Visibility, out: &mut String) {
    if matches!(visibility, Visibility::Public) {
        out.push_str("pub ");
    }
}
