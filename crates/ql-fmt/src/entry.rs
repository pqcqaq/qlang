use ql_ast::{Item, ItemKind, Module};
use ql_lexer::lex_with_trivia;
use ql_parser::{ParseError, parse_source};

use crate::exprs::{format_ident, format_path};
use crate::items::{
    format_enum, format_extend, format_extern_block, format_function, format_global, format_impl,
    format_struct, format_trait, format_type_alias,
};
use crate::trivia::Trivia;

/// Reprint `source` in canonical style, keeping its comments.
///
/// The AST carries no comments, so the source is lexed a second time for them
/// and they are replayed by offset while the AST is printed. Formats that were
/// already canonical come back unchanged.
pub fn format_source(source: &str) -> Result<String, Vec<ParseError>> {
    let module = parse_source(source)?;
    let lexed = lex_with_trivia(source);
    Ok(format_module_with_trivia(&module, &lexed.trivia, source))
}

/// Reprint a parsed module with no comments, for callers that hold only an AST.
pub fn format_module(module: &Module) -> String {
    format_module_with_trivia(module, &[], "")
}

fn format_module_with_trivia(
    module: &Module,
    comments: &[ql_lexer::Comment],
    source: &str,
) -> String {
    let mut out = String::new();
    let mut trivia = Trivia::new(comments, source);

    let mut wrote_header = false;

    if let Some(package) = &module.package {
        if let Some(span) = package.path.first_segment_span() {
            trivia.emit_before(span.start, 0, &mut out);
        }
        out.push_str("package ");
        format_path(&package.path, &mut out);
        out.push('\n');
        wrote_header = true;
    }

    if !module.uses.is_empty() {
        if wrote_header {
            out.push('\n');
        }
        for use_decl in &module.uses {
            if let Some(span) = use_decl.prefix.first_segment_span() {
                trivia.emit_before(span.start, 0, &mut out);
            }
            out.push_str("use ");
            format_path(&use_decl.prefix, &mut out);
            if let Some(group) = &use_decl.group {
                out.push_str(".{");
                for (idx, item) in group.iter().enumerate() {
                    if idx > 0 {
                        out.push_str(", ");
                    }
                    format_ident(&item.name, &mut out);
                    if let Some(alias) = &item.alias {
                        out.push_str(" as ");
                        format_ident(alias, &mut out);
                    }
                }
                out.push('}');
            }
            if let Some(alias) = &use_decl.alias {
                out.push_str(" as ");
                format_ident(alias, &mut out);
            }
            out.push('\n');
        }
        wrote_header = true;
    }

    if !module.items.is_empty() {
        if wrote_header {
            out.push('\n');
        }

        for (idx, item) in module.items.iter().enumerate() {
            if idx > 0 {
                out.push_str("\n\n");
            }
            trivia.emit_before(item.span.start, 0, &mut out);
            format_item(item, 0, &mut trivia, &mut out);
        }
    }

    // Comments after the last item, and a file whose only content is comments.
    trivia.emit_rest(0, &mut out);

    if !out.ends_with('\n') {
        out.push('\n');
    }

    out
}

fn format_item(item: &Item, indent: usize, trivia: &mut Trivia, out: &mut String) {
    match &item.kind {
        ItemKind::Function(function) => format_function(function, indent, true, trivia, out),
        ItemKind::Const(global) => format_global("const", global, indent, trivia, out),
        ItemKind::Static(global) => format_global("static", global, indent, trivia, out),
        ItemKind::Struct(struct_decl) => format_struct(struct_decl, indent, trivia, out),
        ItemKind::Enum(enum_decl) => format_enum(enum_decl, indent, trivia, out),
        ItemKind::Trait(trait_decl) => format_trait(trait_decl, indent, trivia, out),
        ItemKind::Impl(impl_block) => format_impl(impl_block, indent, trivia, out),
        ItemKind::Extend(extend_block) => format_extend(extend_block, indent, trivia, out),
        ItemKind::TypeAlias(type_alias) => format_type_alias(type_alias, indent, trivia, out),
        ItemKind::ExternBlock(extern_block) => {
            format_extern_block(extern_block, indent, trivia, out)
        }
    }
}
