use ql_ast::{Item, ItemKind, Module};
use ql_parser::{ParseError, parse_source};

use crate::exprs::{format_ident, format_path};
use crate::items::{
    format_enum, format_extend, format_extern_block, format_function, format_global, format_impl,
    format_struct, format_trait, format_type_alias,
};

pub fn format_source(source: &str) -> Result<String, Vec<ParseError>> {
    let module = parse_source(source)?;
    Ok(format_module(&module))
}

pub fn format_module(module: &Module) -> String {
    let mut out = String::new();

    if let Some(package) = &module.package {
        out.push_str("package ");
        format_path(&package.path, &mut out);
        out.push('\n');
    }

    if !module.uses.is_empty() {
        if module.package.is_some() {
            out.push('\n');
        }
        for use_decl in &module.uses {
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
    }

    if !module.items.is_empty() {
        if module.package.is_some() || !module.uses.is_empty() {
            out.push('\n');
        }

        for (idx, item) in module.items.iter().enumerate() {
            if idx > 0 {
                out.push_str("\n\n");
            }
            format_item(item, 0, &mut out);
        }
    }

    if !out.ends_with('\n') {
        out.push('\n');
    }

    out
}

fn format_item(item: &Item, indent: usize, out: &mut String) {
    match &item.kind {
        ItemKind::Function(function) => format_function(function, indent, true, out),
        ItemKind::Const(global) => format_global("const", global, indent, out),
        ItemKind::Static(global) => format_global("static", global, indent, out),
        ItemKind::Struct(struct_decl) => format_struct(struct_decl, indent, out),
        ItemKind::Enum(enum_decl) => format_enum(enum_decl, indent, out),
        ItemKind::Trait(trait_decl) => format_trait(trait_decl, indent, out),
        ItemKind::Impl(impl_block) => format_impl(impl_block, indent, out),
        ItemKind::Extend(extend_block) => format_extend(extend_block, indent, out),
        ItemKind::TypeAlias(type_alias) => format_type_alias(type_alias, indent, out),
        ItemKind::ExternBlock(extern_block) => format_extern_block(extern_block, indent, out),
    }
}
