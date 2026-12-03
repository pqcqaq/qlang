use ql_parser::parse_source;

use super::*;

const DEPENDENCY_SOURCE: &str = "pub fn max_int(left: Int, right: Int) -> Int {\n    if left > right {\n        return left\n    }\n    return right\n}\n";

fn dependency_module() -> ql_ast::Module {
    parse_source(DEPENDENCY_SOURCE).unwrap()
}

fn root_module(source: &str) -> ql_ast::Module {
    parse_source(source).unwrap()
}

fn collect(
    source: &str,
    module_import_path: &[String],
) -> (
    Vec<String>,
    Vec<crate::dependency_generic_bridge::SourceRewrite>,
) {
    let dependency = dependency_module();
    let root = root_module(source);
    let occupied_root_names =
        crate::dependency_bridge_imports::collect_top_level_definition_names(&root);
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let mut source_rewrites = Vec::new();
    for item in &dependency.items {
        let ql_ast::ItemKind::Function(function) = &item.kind else {
            continue;
        };
        if collect_package_import_value_aliases(
            "probe.core",
            Path::new("probe/core/qlang.toml"),
            module_import_path,
            function,
            DEPENDENCY_SOURCE,
            &root,
            &occupied_root_names,
            &mut owners_by_symbol,
            &mut declarations,
            &mut source_rewrites,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        )
        .is_err()
        {
            panic!("the aliased module import must bridge without a conflict");
        }
    }
    (declarations, source_rewrites)
}

#[test]
fn aliased_module_import_rewrites_member_reads_to_a_value_alias() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    return core.max_int(40, 2)\n}\n";
    let module_import_path = vec!["std".to_owned(), "core".to_owned()];

    let (declarations, source_rewrites) = collect(source, &module_import_path);

    assert_eq!(
        declarations,
        vec![
            "const __ql_bridge_value_std_core_max_int: (Int, Int) -> Int = __ql_bridge_std_core_max_int"
                .to_owned()
        ]
    );
    assert_eq!(source_rewrites.len(), 1);
    let rewrite = &source_rewrites[0];
    assert_eq!(
        &source[rewrite.span.start..rewrite.span.end],
        "core.max_int"
    );
    assert_eq!(rewrite.replacement, "__ql_bridge_value_std_core_max_int");
}

#[test]
fn aliased_module_import_rewrites_every_member_read() {
    let source = "use std.core as numbers\n\nfn main() -> Int {\n    let larger = numbers.max_int(1, 2)\n    let apply = numbers.max_int\n    return larger + apply(3, 4)\n}\n";
    let module_import_path = vec!["std".to_owned(), "core".to_owned()];

    let (_, source_rewrites) = collect(source, &module_import_path);

    assert_eq!(source_rewrites.len(), 2);
    for rewrite in &source_rewrites {
        assert_eq!(
            &source[rewrite.span.start..rewrite.span.end],
            "numbers.max_int"
        );
    }
}

#[test]
fn grouped_imports_leave_the_source_alone() {
    let source = "use std.core.{max_int}\n\nfn main() -> Int {\n    return max_int(40, 2)\n}\n";
    let module_import_path = vec!["std".to_owned(), "core".to_owned()];

    let (declarations, source_rewrites) = collect(source, &module_import_path);

    assert!(declarations.is_empty());
    assert!(source_rewrites.is_empty());
}

#[test]
fn unrelated_modules_leave_the_source_alone() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    return core.max_int(40, 2)\n}\n";
    let module_import_path = vec!["std".to_owned(), "option".to_owned()];

    let (declarations, source_rewrites) = collect(source, &module_import_path);

    assert!(declarations.is_empty());
    assert!(source_rewrites.is_empty());
}

#[test]
fn a_shadowed_alias_leaves_the_source_alone() {
    let source =
        "use std.core as core\n\nfn main() -> Int {\n    let core = 7\n    return core + 1\n}\n";
    let module_import_path = vec!["std".to_owned(), "core".to_owned()];

    let (declarations, source_rewrites) = collect(source, &module_import_path);

    assert!(declarations.is_empty());
    assert!(source_rewrites.is_empty());
}

#[test]
fn a_local_value_alias_with_the_same_name_is_a_conflict() {
    let source = "use std.core as core\n\nfn main() -> Int {\n    return core.max_int(40, 2)\n}\n\nfn __ql_bridge_value_std_core_max_int() -> Int {\n    return 0\n}\n";
    let module_import_path = vec!["std".to_owned(), "core".to_owned()];
    let dependency = dependency_module();
    let root = root_module(source);
    let occupied_root_names =
        crate::dependency_bridge_imports::collect_top_level_definition_names(&root);
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut error = None;
    for item in &dependency.items {
        let ql_ast::ItemKind::Function(function) = &item.kind else {
            continue;
        };
        if let Err(failure) = collect_package_import_value_aliases(
            "probe.core",
            Path::new("probe/core/qlang.toml"),
            &module_import_path,
            function,
            DEPENDENCY_SOURCE,
            &root,
            &occupied_root_names,
            &mut owners_by_symbol,
            &mut declarations,
            &mut source_rewrites,
            &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        ) {
            error = Some(failure);
        }
    }

    assert!(matches!(
        error,
        Some(DependencyPublicFunctionForwarderError::LocalConflict { symbol })
            if symbol == "__ql_bridge_value_std_core_max_int"
    ));
    assert!(declarations.is_empty());
    assert!(source_rewrites.is_empty());
}
