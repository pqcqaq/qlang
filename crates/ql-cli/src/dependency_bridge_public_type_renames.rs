use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{ItemKind, Module, Visibility};
use ql_project::load_interface_artifact;

use crate::dependency_bridge_imports::dependency_import_local_names;
use crate::dependency_bridge_modules::dependency_interface_module_import_path;

/// The local names the bridge gives the public types of one dependency module.
///
/// Two direct dependencies may both export `pub struct Item`. The bridge copies
/// each declaration into the consumer's root module, so keying the copy by the
/// declared name made the two copies collide no matter what the consumer's
/// imports were named. The bridge now keys each copy by the name the consumer's
/// own source uses for it, which is what makes `use depa.Item as ItemA` next to
/// `use depb.Item as ItemB` work: the two copies become `ItemA` and `ItemB`,
/// and no declaration has to be copied twice.
pub(crate) struct DependencyTypeRenames {
    /// Module import path -> (declared type name -> the name its copy carries).
    by_module_path: BTreeMap<Vec<String>, BTreeMap<String, String>>,
    /// The module aliases the consumer's source spells a dependency type through
    /// (`use depa as depa`), each mapped to the package it names so a
    /// `depa.Item` path can be pointed at the copy's own local name.
    module_aliases: BTreeMap<String, String>,
}

/// The renames a consumer's own source needs, computed from its manifest.
///
/// Every bridge pass needs the same map and each one already re-reads the
/// closure's artifacts, so this keeps the passes from having to thread it.
pub(crate) fn direct_dependency_type_renames_for_source(
    manifest_path: &std::path::Path,
    source: &str,
) -> DependencyTypeRenames {
    let Ok(root_module) = ql_parser::parse_source(source) else {
        return DependencyTypeRenames::empty();
    };
    let Ok(manifest) = ql_project::load_project_manifest(manifest_path) else {
        return DependencyTypeRenames::empty();
    };
    let Ok(dependencies) =
        crate::project_reference_closure::load_reference_manifest_closure(&manifest)
    else {
        return DependencyTypeRenames::empty();
    };
    direct_dependency_type_renames(&dependencies, &root_module)
}

/// The renames a consumer's direct dependency closure needs.
///
/// Reads only the closure's manifests and interface artifacts: the exported type
/// names live in the interface, so no dependency source is re-read here.
pub(crate) fn direct_dependency_type_renames(
    dependencies: &[ql_project::ProjectManifest],
    root_module: &Module,
) -> DependencyTypeRenames {
    let mut modules = Vec::new();
    for dependency in dependencies {
        let Ok(package_name) = ql_project::package_name(dependency) else {
            continue;
        };
        let Ok(interface_path) = ql_project::default_interface_path(dependency) else {
            continue;
        };
        let Ok(artifact) = load_interface_artifact(&interface_path) else {
            continue;
        };
        for interface_module in &artifact.modules {
            let module_import_path =
                dependency_interface_module_import_path(package_name, &interface_module.syntax);
            modules.push((
                package_name.to_owned(),
                module_import_path,
                interface_module.syntax.clone(),
            ));
        }
    }
    dependency_type_renames(root_module, &modules)
}

impl DependencyTypeRenames {
    pub(crate) fn empty() -> Self {
        Self {
            by_module_path: BTreeMap::new(),
            module_aliases: BTreeMap::new(),
        }
    }

    /// The consumer-source rewrites that point each `dep.SomeType` path at the
    /// name its copy carries.
    ///
    /// A consumer that imports a dependency's module (`use depa as depa`) spells
    /// the type as `depa.Item`, which reaches the copy only while the copy is
    /// still spelled `Item`. When the copy had to move off that name, the
    /// consumer's own path has to name the copy's spelling instead.
    pub(crate) fn consumer_rewrites(
        &self,
        source: &str,
    ) -> Vec<crate::dependency_generic_bridge::SourceRewrite> {
        use crate::dependency_generic_bridge::SourceRewrite;
        let mut rewrites = Vec::new();
        if self.module_aliases.is_empty() {
            return rewrites;
        }
        let mut index = 0usize;
        while index < source.len() {
            let Some(character) = source[index..].chars().next() else {
                break;
            };
            if !is_identifier_start(character)
                || (index > 0
                    && source[..index]
                        .chars()
                        .next_back()
                        .is_some_and(is_identifier_continue))
            {
                index += character.len_utf8();
                continue;
            }
            let mut end = index + character.len_utf8();
            while let Some(next) = source[end..].chars().next() {
                if !is_identifier_continue(next) {
                    break;
                }
                end += next.len_utf8();
            }
            let first = &source[index..end];
            // `dep.SomeType`
            if source[end..].starts_with('.') {
                let second_start = end + 1;
                let mut second_end = second_start;
                while let Some(next) = source[second_end..].chars().next() {
                    if !is_identifier_continue(next) {
                        break;
                    }
                    second_end += next.len_utf8();
                }
                let second = &source[second_start..second_end];
                if let Some(replacement) = self.local_name_for_alias(first, second) {
                    // The copy is declared in the consumer's root module, so the
                    // whole `<alias>.<type>` path becomes the copy's own name.
                    rewrites.push(SourceRewrite {
                        span: ql_span::Span::new(index, second_end),
                        replacement,
                    });
                }
                index = second_end;
                continue;
            }
            index = end;
        }
        rewrites
    }

    /// The copy's spelling of `declared_name` when `alias` is the consumer's
    /// module alias for the package that exports it.
    fn local_name_for_alias(&self, alias: &str, declared_name: &str) -> Option<String> {
        let package_name = self.module_aliases.get(alias)?;
        self.by_module_path
            .iter()
            .filter(|(module_path, _)| module_path.first() == Some(package_name))
            .find_map(|(_, renames)| renames.get(declared_name))
            .cloned()
    }

    /// The name this module's copy of `declared_name` carries.
    pub(crate) fn local_name<'a>(
        &'a self,
        module_import_path: &[String],
        declared_name: &'a str,
    ) -> &'a str {
        self.by_module_path
            .get(module_import_path)
            .and_then(|renames| renames.get(declared_name))
            .map(String::as_str)
            .unwrap_or(declared_name)
    }

    /// Spell `text` -- a declaration this module's bridge renders -- with the
    /// renames in place.
    ///
    /// The bridge copies the declaring package's own source text, so every
    /// spelling of a renamed type in it (the declaration itself, a signature, a
    /// method receiver, a `Drop` target) is still the declared name and would
    /// no longer name anything. Whole-identifier replacement is enough: a type is
    /// referred to by its bare name, and the renaming only claims names that no
    /// other top-level definition of the module keeps.
    pub(crate) fn apply(&self, module_import_path: &[String], text: &str) -> String {
        let Some(renames) = self.by_module_path.get(module_import_path) else {
            return text.to_owned();
        };
        let mut renamed = text.to_owned();
        for (declared, local) in renames {
            renamed = rename_identifier(&renamed, declared, local);
        }
        renamed
    }
}

/// Give every public type copy the name the consumer's own module binds it to.
///
/// `modules` is every `(package, module import path, module)` of the direct
/// dependency closure, in declaration order. A type a single package exports
/// keeps its declared name, which is what the common case has always rendered.
/// A type more than one package exports is moved onto the consumer's own local
/// name for it, or onto `<name>__<package>` when the consumer does not import
/// it under a name of its own (a module-qualified `dep.Item` spelling, or no
/// import at all).
pub(crate) fn dependency_type_renames(
    root_module: &Module,
    modules: &[(String, Vec<String>, Module)],
) -> DependencyTypeRenames {
    let mut exported_by_package: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (package_name, _, module) in modules {
        let names = exported_by_package
            .entry(package_name.as_str())
            .or_default();
        for item in &module.items {
            if let Some(name) = public_type_name(item) {
                names.insert(name);
            }
        }
    }
    let mut packages_by_symbol: BTreeMap<&str, usize> = BTreeMap::new();
    for names in exported_by_package.values() {
        for name in names {
            *packages_by_symbol.entry(name).or_default() += 1;
        }
    }

    let mut module_aliases = BTreeMap::new();
    for use_decl in &root_module.uses {
        let (Some(alias), None) = (&use_decl.alias, &use_decl.group) else {
            continue;
        };
        let mut prefix = use_decl.prefix.segments.clone();
        if prefix.len() != 1 {
            continue;
        }
        let Some(package_name) = prefix.pop() else {
            continue;
        };
        module_aliases.insert(alias.clone(), package_name);
    }

    let mut by_module_path = BTreeMap::new();
    for (package_name, module_import_path, module) in modules {
        let mut renames = BTreeMap::new();
        for item in &module.items {
            let Some(name) = public_type_name(item) else {
                continue;
            };
            if packages_by_symbol.get(name).copied().unwrap_or(0) < 2 {
                continue;
            }
            let local_name =
                consumer_local_name(root_module, module_import_path, name, package_name);
            if local_name != name {
                renames.insert(name.to_owned(), local_name);
            }
        }
        if !renames.is_empty() {
            by_module_path.insert(module_import_path.clone(), renames);
        }
    }

    DependencyTypeRenames {
        by_module_path,
        module_aliases,
    }
}

/// The name a public type declaration exports, when the bridge copies it.
fn public_type_name(item: &ql_ast::Item) -> Option<&str> {
    match &item.kind {
        ItemKind::Struct(struct_decl) if struct_decl.visibility == Visibility::Public => {
            Some(struct_decl.name.as_str())
        }
        ItemKind::Enum(enum_decl) if enum_decl.visibility == Visibility::Public => {
            Some(enum_decl.name.as_str())
        }
        ItemKind::TypeAlias(alias)
            if alias.visibility == Visibility::Public
                && !alias.is_opaque
                && alias.generics.is_empty() =>
        {
            Some(alias.name.as_str())
        }
        _ => None,
    }
}

/// The name the consumer's own root module can spell this type by after the
/// bridge declares it there.
///
/// The consumer may bind the type per symbol (`use dep.Item as ItemA`, which is
/// what lets two packages coexist at all) or only through a module alias
/// (`dep.Item`). Only the former gives the copy a name of the consumer's
/// choosing; the latter leaves the declared name to answer for it, so the copy
/// is spelled with the package qualifier instead.
fn consumer_local_name(
    root_module: &Module,
    module_import_path: &[String],
    declared_name: &str,
    package_name: &str,
) -> String {
    let local_names =
        dependency_import_local_names(root_module, module_import_path, declared_name, false);
    match local_names.into_iter().next() {
        Some(local_name) => local_name,
        None => format!("{declared_name}__{package_name}"),
    }
}

/// Replace every whole-identifier occurrence of `declared` in `text` with `local`.
///
/// Copied declarations are plain source text, so this is a scan rather than a
/// walk: comments and string literals are skipped because they may spell a type
/// name as data.
fn rename_identifier(text: &str, declared: &str, local: &str) -> String {
    if declared == local {
        return text.to_owned();
    }
    let bytes = text.as_bytes();
    let mut rendered = String::with_capacity(text.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if let Some(next) = skip_comment_or_literal(text, bytes, index, &mut rendered) {
            index = next;
            continue;
        }
        let Some(character) = text[index..].chars().next() else {
            break;
        };
        if is_identifier_start(character) {
            let mut end = index + character.len_utf8();
            while let Some(next) = text[end..].chars().next() {
                if !is_identifier_continue(next) {
                    break;
                }
                end += next.len_utf8();
            }
            if &text[index..end] == declared {
                rendered.push_str(local);
            } else {
                rendered.push_str(&text[index..end]);
            }
            index = end;
            continue;
        }
        rendered.push(character);
        index = index + character.len_utf8();
    }
    rendered
}

/// Copy a comment or a string/char literal at `index` into `rendered` wholesale.
fn skip_comment_or_literal(
    text: &str,
    bytes: &[u8],
    index: usize,
    rendered: &mut String,
) -> Option<usize> {
    let byte = *bytes.get(index)?;
    let is_line_comment = byte == b'/' && bytes.get(index + 1) == Some(&b'/');
    let is_block_comment = byte == b'/' && bytes.get(index + 1) == Some(&b'*');
    if !is_line_comment && !is_block_comment && byte != b'"' && byte != b'\'' {
        return None;
    }
    let mut end = index;
    if is_line_comment {
        while end < bytes.len() && bytes[end] != b'\n' {
            end += 1;
        }
    } else if is_block_comment {
        end = index + 2;
        while end < bytes.len() && !(bytes[end] == b'*' && bytes.get(end + 1) == Some(&b'/')) {
            end += 1;
        }
        end = (end + 2).min(bytes.len());
    } else {
        let quote = byte;
        end = index + 1;
        while end < bytes.len() {
            if bytes[end] == b'\\' {
                end += 2;
                continue;
            }
            if bytes[end] == quote {
                end += 1;
                break;
            }
            end += 1;
        }
        end = end.min(bytes.len());
    }
    rendered.push_str(&text[index..end]);
    Some(end)
}

fn is_identifier_start(character: char) -> bool {
    character == '_' || character.is_alphabetic()
}

fn is_identifier_continue(character: char) -> bool {
    character == '_' || character.is_alphanumeric()
}

#[cfg(test)]
#[path = "dependency_bridge_public_type_renames_tests.rs"]
mod tests;
