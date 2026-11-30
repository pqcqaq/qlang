use std::collections::BTreeSet;

use ql_parser::parse_source;

use super::*;

fn parsed_function<'a>(module: &'a Module, name: &str) -> &'a FunctionDecl {
    module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Function(function) if function.name == name => Some(function),
            _ => None,
        })
        .expect("function should parse")
}

#[test]
fn imported_type_owners_track_single_and_group_imports() {
    let module = parse_source(
        "use std.option.Option as Opt\nuse std.result.{Result as Outcome, is_ok}\n\npub fn load() -> Outcome[Opt[Int], Int] {\n    return none\n}\n\npub fn probe(value: Opt[Int]) -> Bool {\n    return is_ok(value)\n}\n",
    )
    .unwrap();

    let owners = dependency_module_imported_type_owners(&module);

    assert_eq!(
        owners.get("Opt"),
        Some(&vec!["std".to_owned(), "option".to_owned()])
    );
    assert_eq!(
        owners.get("Outcome"),
        Some(&vec!["std".to_owned(), "result".to_owned()])
    );
    assert!(
        !owners.contains_key("is_ok"),
        "a grouped import that binds a function has no declaration to forward"
    );
}

#[test]
fn imported_type_owners_ignore_module_level_imports() {
    let module = parse_source(
        "use std.array\npub fn peek(values: [Int; 2]) -> Int {\n    return values[0]\n}\n",
    )
    .unwrap();

    let owners = dependency_module_imported_type_owners(&module);

    assert!(
        owners.is_empty(),
        "`use std.array` names a module, not a type"
    );
    let peek = parsed_function(&module, "peek");
    assert!(
        collect_dependency_public_function_imported_type_dependencies(peek, &owners).is_empty()
    );
}

#[test]
fn imported_type_owners_need_a_type_position_use() {
    let module = parse_source(
        "use std.option.Option as Opt\n\npub fn wrap() -> Opt[Int] {\n    return none\n}\n\npub fn unwrap(value: Int) -> Int {\n    return value\n}\n",
    )
    .unwrap();

    let owners = dependency_module_imported_type_owners(&module);

    assert_eq!(
        owners.len(),
        1,
        "only the name the module writes as a type is forwarded"
    );
    assert!(owners.contains_key("Opt"));
}

#[test]
fn function_signatures_report_imported_type_dependencies() {
    let module = parse_source(
        "use std.option.Option as Opt\nuse std.core.Issue\n\npub fn choose(values: [Opt[Int]; 2]) -> Opt[Int] {\n    return values[0]\n}\n\npub fn current() -> Issue {\n    return none\n}\n",
    )
    .unwrap();
    let owners = dependency_module_imported_type_owners(&module);

    let choose = parsed_function(&module, "choose");
    let dependencies =
        collect_dependency_public_function_imported_type_dependencies(choose, &owners);
    let option = vec!["std".to_owned(), "option".to_owned()];
    assert_eq!(
        dependencies.get(&option),
        Some(&BTreeSet::from(["Opt".to_owned()])),
        "an aggregate parameter and the return type both name the imported type once"
    );
    assert_eq!(dependencies.len(), 1);

    let current = parsed_function(&module, "current");
    let dependencies =
        collect_dependency_public_function_imported_type_dependencies(current, &owners);
    let core = vec!["std".to_owned(), "core".to_owned()];
    assert_eq!(
        dependencies.get(&core),
        Some(&BTreeSet::from(["Issue".to_owned()]))
    );
}

#[test]
fn imported_type_dependencies_use_local_names_not_written_paths() {
    let module = parse_source(
        "use std.option.Option as Opt\n\npub fn wrap() -> Option[Int] {\n    return none\n}\n",
    )
    .unwrap();
    let owners = dependency_module_imported_type_owners(&module);

    let wrap = parsed_function(&module, "wrap");
    let dependencies = collect_dependency_public_function_imported_type_dependencies(wrap, &owners);

    assert!(
        dependencies.is_empty(),
        "the signature spells `Option`, which is not the name this module imported"
    );
}
