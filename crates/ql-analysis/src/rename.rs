//! Import-binding lookup and rename validation.

use ql_lexer::is_keyword;
use ql_lexer::is_valid_identifier;
use ql_resolve::ImportBinding;

use crate::query::{RenameError, SymbolKind};
use crate::types::{
    DependencyInterface, DependencySymbol, DependencyValueDefinitionRename,
    DependencyValueOccurrence, PackageAnalysis,
};
pub(crate) fn dependency_import_binding_for_local_name<'a>(
    package: &'a PackageAnalysis,
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<(&'a DependencyInterface, &'a DependencySymbol)> {
    let mut matches = module
        .uses
        .iter()
        .flat_map(|use_decl| dependency_import_bindings_for_local_name(use_decl, local_name))
        .filter_map(|binding| package.resolve_dependency_import_binding(&binding))
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return None;
    }
    matches.pop()
}

pub(crate) fn dependency_unique_import_binding_for_local_name(
    module: &ql_ast::Module,
    local_name: &str,
) -> Option<ImportBinding> {
    let mut matches = module
        .uses
        .iter()
        .flat_map(|use_decl| dependency_import_bindings_for_local_name(use_decl, local_name))
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return None;
    }
    matches.pop()
}

fn dependency_import_bindings_for_local_name(
    use_decl: &ql_ast::UseDecl,
    local_name: &str,
) -> Vec<ImportBinding> {
    if let Some(group) = &use_decl.group {
        group
            .iter()
            .filter_map(|item| {
                let binding = ImportBinding::grouped(&use_decl.prefix, item);
                (binding.local_name == local_name).then_some(binding)
            })
            .collect()
    } else {
        let binding = ImportBinding::direct(use_decl);
        if binding.local_name == local_name {
            vec![binding]
        } else {
            Vec::new()
        }
    }
}

pub(crate) fn dependency_import_bindings_for_use_decl(
    use_decl: &ql_ast::UseDecl,
) -> Vec<ImportBinding> {
    if let Some(group) = &use_decl.group {
        group
            .iter()
            .map(|item| ImportBinding::grouped(&use_decl.prefix, item))
            .collect()
    } else {
        vec![ImportBinding::direct(use_decl)]
    }
}

pub(crate) fn dependency_import_binding_imported_name(binding: &ImportBinding) -> Option<&str> {
    binding.path.segments.last().map(String::as_str)
}

pub(crate) fn dependency_import_binding_uses_direct_local_name(binding: &ImportBinding) -> bool {
    dependency_import_binding_imported_name(binding)
        .is_some_and(|imported_name| binding.local_name == imported_name)
}

pub(crate) fn dependency_value_occurrence_supports_same_file_rename(
    occurrence: &DependencyValueOccurrence,
) -> bool {
    matches!(occurrence.kind, SymbolKind::Local | SymbolKind::Parameter)
}

pub(crate) fn dependency_value_occurrence_matches_rename_target(
    occurrence: &DependencyValueOccurrence,
    target: &DependencyValueOccurrence,
) -> bool {
    occurrence.kind == target.kind
        && occurrence.local_name == target.local_name
        && occurrence.definition_span == target.definition_span
        && occurrence.package_name == target.package_name
        && occurrence.source_path == target.source_path
        && occurrence.struct_name == target.struct_name
        && occurrence.path == target.path
}

pub(crate) fn dependency_value_occurrence_rename_replacement(
    occurrence: &DependencyValueOccurrence,
    new_name: &str,
) -> String {
    if occurrence.is_definition {
        if let DependencyValueDefinitionRename::StructShorthandField { field_name } =
            &occurrence.definition_rename
        {
            return format!("{field_name}: {new_name}");
        }
    }

    new_name.to_owned()
}

pub(crate) fn validate_dependency_rename_text(text: &str) -> Result<(), RenameError> {
    let escaped = text
        .strip_prefix('`')
        .and_then(|value| value.strip_suffix('`'));
    if let Some(inner) = escaped {
        return is_valid_identifier(inner)
            .then_some(())
            .ok_or_else(|| RenameError::InvalidIdentifier(text.to_owned()));
    }

    if !is_valid_identifier(text) {
        return Err(RenameError::InvalidIdentifier(text.to_owned()));
    }
    if is_keyword(text) {
        return Err(RenameError::Keyword(text.to_owned()));
    }

    Ok(())
}
