mod support;

use ql_typeck::{
    ImportedMethod, ImportedMethodOrigin, ImportedMethodTable, ImportedType, ReceiverKind,
};
use support::imported_method_diagnostic_messages;

const IMPORTED_TYPE: &str = "dep.Bag";

fn method(
    name: &str,
    receiver: ReceiverKind,
    params: Vec<ImportedType>,
    ret: Option<ImportedType>,
    is_public: bool,
) -> ImportedMethod {
    ImportedMethod {
        name: name.to_owned(),
        receiver: Some(receiver),
        params,
        ret,
        is_public,
        type_generics: Vec::new(),
        origin: ImportedMethodOrigin {
            type_path: IMPORTED_TYPE.to_owned(),
            package: "dep".to_owned(),
            source_path: "src/lib.ql".to_owned(),
            line: 7,
        },
    }
}

fn push_method() -> ImportedMethod {
    method(
        "push",
        ReceiverKind::Mutable,
        vec![ImportedType::Builtin(
            ql_typeck::builtin_type("Int").unwrap(),
        )],
        None,
        true,
    )
}

fn len_method() -> ImportedMethod {
    method(
        "len",
        ReceiverKind::ReadOnly,
        Vec::new(),
        Some(ImportedType::Builtin(
            ql_typeck::builtin_type("Int").unwrap(),
        )),
        true,
    )
}

fn bag_table(methods: Vec<ImportedMethod>) -> ImportedMethodTable {
    let mut table = ImportedMethodTable::new();
    table.insert_type(IMPORTED_TYPE);
    for method in methods {
        table.push_method(IMPORTED_TYPE, method);
    }
    table
}

fn bag_source(body: &str) -> String {
    format!("use dep.Bag\n\nfn consume(bag: Bag, amount: Int) -> Int {{\n{body}}}\n")
}

fn assert_no_diagnostics(source: &str, table: &ImportedMethodTable) {
    let messages = imported_method_diagnostic_messages(source, table);
    assert!(
        messages.is_empty(),
        "expected no diagnostics, got {messages:?}"
    );
}

#[test]
fn auto_discovers_methods_of_an_imported_type() {
    let table = bag_table(vec![push_method(), len_method()]);
    assert_no_diagnostics(
        &bag_source("    bag.push(amount)\n    return bag.len()\n"),
        &table,
    );
}

#[test]
fn explicit_method_import_coexists_with_auto_discovery() {
    let table = bag_table(vec![push_method(), len_method()]);
    let source = "use dep.Bag\nuse dep.Bag.push\n\nfn consume(bag: Bag, amount: Int) -> Int {\n    bag.push(amount)\n    return bag.len()\n}\n";
    assert_no_diagnostics(source, &table);
}

#[test]
fn reports_ambiguity_with_every_candidate() {
    let table = bag_table(vec![
        method(
            "total",
            ReceiverKind::ReadOnly,
            Vec::new(),
            Some(ImportedType::Builtin(
                ql_typeck::builtin_type("Int").unwrap(),
            )),
            true,
        ),
        method(
            "total",
            ReceiverKind::ReadOnly,
            Vec::new(),
            Some(ImportedType::Builtin(
                ql_typeck::builtin_type("Int").unwrap(),
            )),
            true,
        ),
    ]);
    let source = bag_source("    return bag.total()\n");
    let (_, result) = support::analyze_with_imported_methods(&source, &table);
    let diagnostics = result.into_diagnostics();
    assert_eq!(diagnostics.len(), 1, "expected one ambiguity diagnostic");
    assert!(
        diagnostics[0]
            .message
            .contains("ambiguous method `total` on type `dep.Bag`"),
        "got {:?}",
        diagnostics[0].message
    );
    let notes = diagnostics[0].notes.join("\n");
    assert!(notes.contains("candidate 1"), "got {notes:?}");
    assert!(notes.contains("candidate 2"), "got {notes:?}");
    assert!(notes.contains("keep exactly one of them"), "got {notes:?}");
}

#[test]
fn reports_private_methods_without_exposing_them() {
    let mut secret = method(
        "secret",
        ReceiverKind::ReadOnly,
        Vec::new(),
        Some(ImportedType::Builtin(
            ql_typeck::builtin_type("Int").unwrap(),
        )),
        false,
    );
    secret.origin.line = 15;
    let table = bag_table(vec![secret]);
    let messages =
        imported_method_diagnostic_messages(&bag_source("    return bag.secret()\n"), &table);
    assert_eq!(messages.len(), 1, "got {messages:?}");
    assert!(
        messages[0].contains("is private to package `dep`"),
        "got {:?}",
        messages[0]
    );
}

#[test]
fn reports_missing_members_of_a_known_imported_type() {
    let table = bag_table(vec![push_method(), len_method()]);
    let messages =
        imported_method_diagnostic_messages(&bag_source("    return bag.bogus(amount)\n"), &table);
    assert_eq!(messages.len(), 1, "got {messages:?}");
    assert!(
        messages[0].contains("unknown member `bogus` on type `dep.Bag`"),
        "got {:?}",
        messages[0]
    );
}

#[test]
fn leaves_unimported_types_silent_as_before() {
    let table = ImportedMethodTable::new();
    assert_no_diagnostics(&bag_source("    return bag.bogus(amount)\n"), &table);
}

#[test]
fn substitutes_generic_type_arguments_into_imported_method_signatures() {
    let mut table = ImportedMethodTable::new();
    table.insert_type("dep.Shelf");
    table.push_method(
        "dep.Shelf",
        ImportedMethod {
            name: "store".to_owned(),
            receiver: Some(ReceiverKind::Mutable),
            params: vec![ImportedType::Generic("T".to_owned())],
            ret: None,
            is_public: true,
            type_generics: vec!["T".to_owned()],
            origin: ImportedMethodOrigin {
                type_path: "dep.Shelf".to_owned(),
                package: "dep".to_owned(),
                source_path: "src/lib.ql".to_owned(),
                line: 3,
            },
        },
    );
    let source = "use dep.Shelf\n\nfn consume(shelf: Shelf[Int]) -> Void {\n    shelf.store(7)\n    return\n}\n";
    assert_no_diagnostics(source, &table);
}
