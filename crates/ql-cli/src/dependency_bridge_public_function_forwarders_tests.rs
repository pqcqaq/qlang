use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ql_parser::parse_source;

use super::*;
use crate::dependency_bridge_imports::{
    collect_imported_dependency_externs, collect_top_level_definition_names,
};

#[test]
fn module_function_forwarders_report_local_conflicts() {
    let dependency_source = "pub fn add(value: Int) -> Int { return value + 1 }\n";
    let dependency_module = parse_source(dependency_source).unwrap();
    // The conflict is on the *rendered local name*, not on the exporting symbol
    // name: the root imports `dep.add` unaliased, so the bridge would have to
    // declare `const add` next to the root's own `fn add`.
    let root_source = "use dep.add\nfn add(value: Int) -> Int { return value }\n";
    let root_module = parse_source(root_source).unwrap();
    let occupied_root_names = collect_top_level_definition_names(&root_module);
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut rendered_specializations = BTreeSet::new();

    let error = collect_dependency_module_public_function_forwarders(
        "dep",
        &PathBuf::from("dep/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        None,
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    )
    .unwrap_err();

    assert!(matches!(
        error,
        DependencyPublicFunctionForwarderError::LocalConflict { symbol } if symbol == "add"
    ));
    assert!(forwarders.is_empty());
    assert!(source_rewrites.is_empty());
    assert!(required_types_by_module_path.is_empty());
}

#[test]
fn module_function_forwarders_allow_root_definition_shadowing_the_exporting_name() {
    // A root top-level `add` and a dependency `pub fn add` coexist as long as the
    // consumer imports the dependency symbol under its own local name: the bridge
    // declares only the module-qualified `extern "c"` entry point plus
    // `const dep_add`, and each call keeps resolving to its own definition.
    let dependency_source = "pub fn add(value: Int) -> Int { return value + 1 }\n";
    let dependency_module = parse_source(dependency_source).unwrap();
    let root_source = "use dep.add as dep_add\nfn add(value: Int) -> Int { return value }\n";
    let root_module = parse_source(root_source).unwrap();
    let occupied_root_names = collect_top_level_definition_names(&root_module);
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut rendered_specializations = BTreeSet::new();

    let result = collect_dependency_module_public_function_forwarders(
        "dep",
        &PathBuf::from("dep/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        None,
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    );
    assert!(result.is_ok());

    assert_eq!(forwarders.len(), 1);
    assert!(forwarders[0].contains("extern \"c\" fn __ql_bridge_dep_add("));
    assert!(forwarders[0].contains("const dep_add:"));
    assert!(!forwarders[0].contains("const add:"));
}

#[test]
fn module_function_forwarders_report_dependency_conflicts() {
    let dependency_source = "pub fn add(value: Int) -> Int { return value + 1 }\n";
    let dependency_module = parse_source(dependency_source).unwrap();
    let root_source = "";
    let root_module = parse_source(root_source).unwrap();
    let occupied_root_names = BTreeSet::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut rendered_specializations = BTreeSet::new();

    let first_result = collect_dependency_module_public_function_forwarders(
        "first",
        &PathBuf::from("first/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        None,
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    );
    assert!(first_result.is_ok());
    let error = collect_dependency_module_public_function_forwarders(
        "second",
        &PathBuf::from("second/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        None,
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    )
    .unwrap_err();

    assert!(matches!(
        error,
        DependencyPublicFunctionForwarderError::DependencyConflict { symbol, owner }
            if symbol == "add"
                && owner.package_name == "first"
                && owner.manifest_path == PathBuf::from("first/qlang.toml")
    ));
    assert_eq!(forwarders.len(), 1);
}

fn dependency_module_paths() -> BTreeSet<Vec<String>> {
    let mut paths = BTreeSet::new();
    paths.insert(vec!["dep".to_owned()]);
    paths
}

/// `use dep.Option.{is_some}` names a module-level function through a scope
/// segment that is not a type of `dep`, so the bridge has to bind `is_some` in
/// the consumer: without the `const` alias the call reaches the code generator
/// with no declaration in the module ("does not support imported value
/// lowering yet").
#[test]
fn type_scoped_group_import_binds_module_level_function() {
    let dependency_source = "pub fn is_some(value: Int) -> Bool {\n    return value > 0\n}\n";
    let dependency_module = parse_source(dependency_source).unwrap();
    let root_source = "use dep.Option.{is_some}\n\nfn main() -> Int {\n    return 0\n}\n";
    let root_module = parse_source(root_source).unwrap();
    let imported_externs =
        collect_imported_dependency_externs(&root_module, &dependency_module_paths());
    let occupied_root_names = BTreeSet::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut rendered_specializations = BTreeSet::new();

    collect_dependency_module_public_function_forwarders(
        "dep",
        &PathBuf::from("dep/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        Some(&imported_externs),
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    )
    .unwrap_or_else(|_| panic!("a type-scoped group import of a module function should bridge"));

    let rendered = forwarders.join("\n");
    assert!(
        rendered.contains("const is_some"),
        "the module-level function needs a consumer declaration: {rendered}"
    );
}

/// `use dep.String.{slice}` where `String` really provides `slice` as an
/// associated function binds through the method bridge. The module-level
/// `slice` of the same package must not also be forwarded: two top-level
/// `slice` definitions in one merged unit are rejected as duplicates.
#[test]
fn type_scoped_group_import_defers_to_associated_function() {
    let dependency_source = "pub struct String {
    pub width: Int,
}

extend String {
    pub fn slice(&self, start: Int) -> Int {
        return start
    }
}

pub fn slice(text: String, start: Int) -> Int {
    return start
}
";
    let dependency_module = parse_source(dependency_source).unwrap();
    let root_source = "use dep.String.{slice}\n\nfn main() -> Int {\n    return 0\n}\n";
    let root_module = parse_source(root_source).unwrap();
    let imported_externs =
        collect_imported_dependency_externs(&root_module, &dependency_module_paths());
    let occupied_root_names = BTreeSet::new();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();
    let mut source_rewrites = Vec::new();
    let mut rendered_specializations = BTreeSet::new();

    collect_dependency_module_public_function_forwarders(
        "dep",
        &PathBuf::from("dep/qlang.toml"),
        &dependency_module,
        dependency_source,
        &root_module,
        Some(&imported_externs),
        None,
        &occupied_root_names,
        &[],
        &[],
        &mut required_types_by_module_path,
        &mut owners_by_symbol,
        &mut forwarders,
        &mut source_rewrites,
        &mut rendered_specializations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    )
    .unwrap_or_else(|_| panic!("the associated-function binding should bridge"));

    let rendered = forwarders.join("\n");
    assert!(
        !rendered.contains("const slice"),
        "the associated function's declaration must not be shadowed: {rendered}"
    );
}
