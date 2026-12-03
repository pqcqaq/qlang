use ql_ast::Module;
use ql_parser::parse_source;

use super::*;

const DEPENDENCY_SOURCE: &str = "pub struct Item { value: Int }\npub enum Kind { A, B }\npub type Alias = Item\npub struct Only { value: Int }\n";
/// The same two shared types and nothing else, so `Only` belongs to `depa` alone.
const OTHER_DEPENDENCY_SOURCE: &str = "pub struct Item { value: Int }\npub enum Kind { A, B }\n";

fn dependency_module() -> Module {
    parse_source(DEPENDENCY_SOURCE).unwrap()
}

fn other_dependency_module() -> Module {
    parse_source(OTHER_DEPENDENCY_SOURCE).unwrap()
}

/// A consumer that renames both packages' `Item` gives the bridge two local names
/// to work with, so neither copy is keyed by the declared name.
#[test]
fn renamed_imports_key_each_package_copy_by_the_consumers_own_name() {
    let root = parse_source("use depa.Item as ItemA\nuse depb.Item as ItemB\n").unwrap();
    let modules = vec![
        (
            "depa".to_owned(),
            vec!["depa".to_owned()],
            dependency_module(),
        ),
        (
            "depb".to_owned(),
            vec!["depb".to_owned()],
            other_dependency_module(),
        ),
    ];

    let renames = dependency_type_renames(&root, &modules);

    assert_eq!(renames.local_name(&["depa".to_owned()], "Item"), "ItemA");
    assert_eq!(renames.local_name(&["depb".to_owned()], "Item"), "ItemB");
    // A type only one package exports keeps its declared name.
    assert_eq!(renames.local_name(&["depa".to_owned()], "Only"), "Only");
}

/// A type the consumer spells through a module alias has no local name of its
/// own, so the copy is spelled with the package qualifier and the consumer's
/// own `depa.Item` path is rewritten to it.
#[test]
fn module_alias_imports_qualify_the_copy_and_rewrite_the_consumer() {
    let source = "use depa as depa\nuse depb as depb\n\nfn main() -> Int {\n    let x: depa.Item = depa.Item { value: 1 }\n    let y: depb.Item = depb.make(2)\n    return x.value\n}\n";
    let root = parse_source(source).unwrap();
    let modules = vec![
        (
            "depa".to_owned(),
            vec!["depa".to_owned()],
            dependency_module(),
        ),
        (
            "depb".to_owned(),
            vec!["depb".to_owned()],
            other_dependency_module(),
        ),
    ];

    let renames = dependency_type_renames(&root, &modules);
    assert_eq!(
        renames.local_name(&["depa".to_owned()], "Item"),
        "Item__depa"
    );

    let rewrites = renames.consumer_rewrites(source);
    // Both spellings of `depa.Item` -- the annotation and the literal -- are
    // rewritten, so the distinct replacements are what the test pins down.
    let mut replacements = rewrites
        .iter()
        .map(|rewrite| rewrite.replacement.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    assert_eq!(replacements, vec!["Item__depa", "Item__depb"]);
}

/// The copied declaration keeps the declaring package's type expressions, so the
/// rename has to reach the declaration's own body as well as its name.
#[test]
fn a_copied_declaration_is_renamed_where_it_names_a_renamed_type() {
    let root = parse_source("use depa.Item as ItemA\nuse depb.Item as ItemB\n").unwrap();
    let modules = vec![
        (
            "depa".to_owned(),
            vec!["depa".to_owned()],
            dependency_module(),
        ),
        (
            "depb".to_owned(),
            vec!["depb".to_owned()],
            other_dependency_module(),
        ),
    ];
    let renames = dependency_type_renames(&root, &modules);

    let rendered = renames.apply(
        &["depa".to_owned()],
        "pub struct Item { value: Int }\npub fn take(item: Item) -> Item { return item }",
    );

    assert!(
        rendered.contains("pub struct ItemA { value: Int }"),
        "{rendered}"
    );
    assert!(
        rendered.contains("fn take(item: ItemA) -> ItemA"),
        "{rendered}"
    );
}

/// A consumer that does not rename either import really does name both packages'
/// type by the same local name, which the bridge has to keep reporting.
#[test]
fn unrenamed_imports_leave_the_declared_name_colliding() {
    let root = parse_source("use depa.Item\nuse depb.Item\n").unwrap();
    let modules = vec![
        (
            "depa".to_owned(),
            vec!["depa".to_owned()],
            dependency_module(),
        ),
        (
            "depb".to_owned(),
            vec!["depb".to_owned()],
            other_dependency_module(),
        ),
    ];

    let renames = dependency_type_renames(&root, &modules);

    // Neither import renames, so both packages' copy really is spelled `Item`
    // in the consumer's module and the bridge reports the genuine collision.
    assert_eq!(renames.local_name(&["depa".to_owned()], "Item"), "Item");
    assert_eq!(renames.local_name(&["depb".to_owned()], "Item"), "Item");
}

/// A declaration the consumer neither renames nor reaches by module alias needs no
/// rewrite, so the common single-package bridge is unchanged.
#[test]
fn a_single_package_needs_no_renaming_at_all() {
    let root = parse_source("use depa.Item as ItemA\n").unwrap();
    let modules = vec![(
        "depa".to_owned(),
        vec!["depa".to_owned()],
        dependency_module(),
    )];

    let renames = dependency_type_renames(&root, &modules);

    assert_eq!(renames.local_name(&["depa".to_owned()], "Item"), "Item");
    assert_eq!(renames.local_name(&["depa".to_owned()], "Only"), "Only");
}

/// A rename never reaches a string literal or a comment, which may spell the type
/// name as data.
#[test]
fn renames_skip_comments_and_string_literals() {
    let renamed = rename_identifier(
        "pub fn render(item: Item) -> Str { // Item stays here\n    return \"Item\"\n}",
        "Item",
        "ItemA",
    );

    assert!(renamed.contains("item: ItemA"), "{renamed}");
    assert!(renamed.contains("// Item stays here"), "{renamed}");
    assert!(renamed.contains("\"Item\""), "{renamed}");
}

/// A declaration may carry non-ASCII text — a field name, or a comment in
/// any language — and copying it must not decode those bytes one at a time.
#[test]
fn renames_keep_non_ascii_text_byte_for_byte() {
    let renamed = rename_identifier(
        "pub struct Item {\n    /// 值\n    pub 值: Int,\n}\n\npub fn take(item: Item) -> Item { return item }",
        "Item",
        "ItemA",
    );

    assert!(renamed.contains("pub struct ItemA {"), "{renamed}");
    assert!(renamed.contains("/// 值"), "{renamed}");
    assert!(renamed.contains("pub 值: Int"), "{renamed}");
    assert!(
        renamed.contains("fn take(item: ItemA) -> ItemA"),
        "{renamed}"
    );
}

/// A package result is a `BTreeMap` keyed by module import path, so the same
/// declared name in two modules of one package renames independently.
#[test]
fn renames_are_keyed_per_module_import_path() {
    let root = parse_source("use depa.Item as ItemA\nuse depb.Item as ItemB\n").unwrap();
    let modules = vec![
        (
            "depa".to_owned(),
            vec!["depa".to_owned(), "one".to_owned()],
            dependency_module(),
        ),
        (
            "depa".to_owned(),
            vec!["depa".to_owned(), "two".to_owned()],
            dependency_module(),
        ),
        (
            "depb".to_owned(),
            vec!["depb".to_owned()],
            other_dependency_module(),
        ),
    ];

    let renames = dependency_type_renames(&root, &modules);
    let mut names = Vec::new();
    for module_import_path in [
        vec!["depa".to_owned(), "one".to_owned()],
        vec!["depa".to_owned(), "two".to_owned()],
    ] {
        names.push(renames.local_name(&module_import_path, "Item").to_owned());
    }

    assert!(names.iter().all(|name| name != "Item"), "{names:?}");
}
