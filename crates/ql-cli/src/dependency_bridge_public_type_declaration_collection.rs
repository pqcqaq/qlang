use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ql_ast::{ItemKind, Module, Visibility};

use crate::dependency_bridge_imports::{ImportedDependencyExterns, dependency_extern_is_imported};
use crate::dependency_bridge_modules::dependency_interface_module_import_path;
use crate::dependency_bridge_names::{
    DependencyExternOwner, record_dependency_extern_declaration, span_text,
};
use crate::dependency_bridge_public_type_errors::DependencyPublicTypeBridgeError;
use crate::dependency_bridge_public_type_renames::DependencyTypeRenames;
use crate::dependency_bridge_public_types::{
    dependency_public_type_bridge_candidates, dependency_public_type_bridge_order,
};

pub(crate) fn collect_dependency_module_public_type_declarations(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module: &Module,
    contents: &str,
    imported_externs: Option<&ImportedDependencyExterns>,
    required_type_names: Option<&BTreeSet<String>>,
    occupied_root_names: &BTreeSet<String>,
    foreign: bool,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    declarations: &mut Vec<String>,
    type_renames: &DependencyTypeRenames,
) -> Result<(), DependencyPublicTypeBridgeError> {
    let module_import_path = dependency_interface_module_import_path(dependency_package, module);
    let type_candidates = dependency_public_type_bridge_candidates(module);
    let mut emitted: BTreeSet<String> = BTreeSet::new();

    for item in &module.items {
        let type_name = match &item.kind {
            ItemKind::Struct(struct_decl) if struct_decl.visibility == Visibility::Public => {
                struct_decl.name.as_str()
            }
            ItemKind::Enum(enum_decl) if enum_decl.visibility == Visibility::Public => {
                enum_decl.name.as_str()
            }
            ItemKind::TypeAlias(alias)
                if alias.visibility == Visibility::Public
                    && !alias.is_opaque
                    && alias.generics.is_empty() =>
            {
                alias.name.as_str()
            }
            _ => continue,
        };
        let imported = imported_externs.is_none_or(|imports| {
            dependency_extern_is_imported(imports, &module_import_path, type_name)
        });
        let required_by_bridge = required_type_names
            .is_some_and(|required_type_names| required_type_names.contains(type_name));
        if !imported && !required_by_bridge {
            continue;
        }

        let Some(ordered_symbols) =
            dependency_public_type_bridge_order(type_name, &type_candidates)
        else {
            continue;
        };

        for ordered_symbol in ordered_symbols {
            if emitted.contains(&ordered_symbol) {
                continue;
            }
            // The copy answers for the name the *consumer's* own import gives
            // it, not the name the declaring package used, so two packages may
            // both export `Item` as long as the consumer renamed them.
            let local_symbol = type_renames
                .local_name(&module_import_path, &ordered_symbol)
                .to_owned();
            if occupied_root_names.contains(&local_symbol) {
                return Err(DependencyPublicTypeBridgeError::LocalConflict {
                    symbol: local_symbol,
                });
            }
            // 候选表来自桥接后的依赖源码；查不到说明依赖接口里确实声明了这个
            // 符号，却没有任何可搬运的声明——这是依赖输入的问题，不是编译器
            // 不变量错误，所以必须变成可诊断的错误而不是 panic。
            let candidate = type_candidates.get(&ordered_symbol).ok_or_else(|| {
                DependencyPublicTypeBridgeError::UnsupportedSymbol {
                    symbol: ordered_symbol.clone(),
                }
            })?;
            let declaration = type_renames.apply(
                &module_import_path,
                &span_text(contents, candidate.item.span),
            );
            record_dependency_extern_declaration(
                dependency_package,
                dependency_manifest_path,
                &local_symbol,
                foreign_type_declaration(&declaration, foreign),
                owners_by_symbol,
                declarations,
            )
            .map_err(|(symbol, owner)| {
                DependencyPublicTypeBridgeError::DependencyConflict { symbol, owner }
            })?;
            emitted.insert(ordered_symbol.clone());
        }
    }

    Ok(())
}

/// Spell a copied declaration as one that came from another package.
///
/// The bridge copies the declaring package's own source text, so the consumer
/// module sees an ordinary `struct`/`enum` item. Marking it `extern` is what
/// lets the type checker keep a non-`pub` field out of reach here while the
/// declaring package keeps it reachable. A declaration copied from the same
/// package's own sibling module is not foreign, so it stays plain and nothing
/// about it changes.
///
/// Only a `struct` or an `enum` has an `extern` spelling: `extern "c"` needs
/// an ABI string, and a `type` alias has no `extern` form at all, so an
/// aliased type is copied verbatim. A declaration that already carries
/// `extern ` keeps it.
fn foreign_type_declaration(declaration: &str, foreign: bool) -> String {
    if !foreign {
        return declaration.to_owned();
    }
    let trimmed = declaration.trim_start();
    if trimmed.starts_with("extern ") || trimmed.starts_with("pub extern ") {
        return declaration.to_owned();
    }
    let indent_len = declaration.len() - trimmed.len();
    let (visibility, rest) = match trimmed.strip_prefix("pub ") {
        Some(rest) => ("pub ", rest),
        None => ("", trimmed),
    };
    if !declares_extern_type(rest) {
        return declaration.to_owned();
    }
    let mut rendered = String::with_capacity(declaration.len() + "extern pub ".len());
    rendered.push_str(&declaration[..indent_len]);
    rendered.push_str(visibility);
    rendered.push_str("extern ");
    rendered.push_str(rest);
    rendered
}

/// Whether the item under `rest` is a `struct`/`enum` declaration, the only
/// kinds an `extern` prefix marks as declared by another package.
fn declares_extern_type(rest: &str) -> bool {
    let mut keywords = rest.split_whitespace();
    match keywords.next() {
        Some("struct") | Some("enum") => true,
        Some("data") => matches!(keywords.next(), Some("struct")),
        _ => false,
    }
}

#[cfg(test)]
#[path = "dependency_bridge_public_type_declaration_collection_tests.rs"]
mod tests;
