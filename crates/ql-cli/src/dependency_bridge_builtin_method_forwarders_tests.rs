use ql_parser::parse_source;

use super::*;

/// The collector as the renderers call it, for the tests that assert on the
/// rendered text: the empty rename table is what the package-under-test path
/// passes, and the required-type map is returned so a test can assert on it.
#[allow(clippy::too_many_arguments)]
fn collect_builtin_method_forwarders_for_test(
    dependency_package: &str,
    dependency_manifest_path: &Path,
    module: &Module,
    contents: &str,
    imported_builtin_methods: Option<&BTreeMap<String, Option<BTreeSet<String>>>>,
    consumer_module: Option<&Module>,
    owners_by_symbol: &mut BTreeMap<String, DependencyExternOwner>,
    declarations: &mut Vec<String>,
) -> Result<BTreeMap<Vec<String>, BTreeSet<String>>, DependencyPublicExtendMethodBridgeError> {
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    collect_dependency_module_builtin_method_forwarders(
        dependency_package,
        dependency_manifest_path,
        module,
        contents,
        imported_builtin_methods,
        consumer_module,
        &mut required_types_by_module_path,
        owners_by_symbol,
        declarations,
        &DependencyTypeRenames::empty(),
    )?;
    Ok(required_types_by_module_path)
}

fn imported_for(consumer_source: &str) -> BTreeMap<String, Option<BTreeSet<String>>> {
    let consumer_module = parse_source(consumer_source).unwrap();
    collect_imported_dependency_builtin_methods(&consumer_module, &["texts".to_owned()])
}

#[test]
fn importing_a_builtin_type_imports_every_extend_method_of_it() {
    let imported = imported_for("use texts.String\n");

    assert_eq!(imported.get("String"), Some(&None));
}

#[test]
fn importing_one_extend_method_stays_specific() {
    let imported = imported_for("use texts.String.size\n");

    assert_eq!(
        imported.get("String"),
        Some(&Some(BTreeSet::from(["size".to_owned()])))
    );
}

#[test]
fn two_extend_method_imports_of_one_builtin_type_are_collected() {
    let imported = imported_for("use texts.String.size\nuse texts.String.trimmed\n");

    assert_eq!(
        imported.get("String"),
        Some(&Some(BTreeSet::from([
            "size".to_owned(),
            "trimmed".to_owned()
        ])))
    );
}

#[test]
fn a_group_import_of_one_builtin_type_still_imports_every_extend_method_of_it() {
    let imported = imported_for("use texts.{String, Int}\n");

    assert_eq!(imported.get("String"), Some(&None));
}

#[test]
fn a_group_import_of_several_extend_methods_of_one_builtin_type_is_collected() {
    let imported = imported_for("use texts.String.{size, trimmed}\n");

    assert_eq!(
        imported.get("String"),
        Some(&Some(BTreeSet::from([
            "size".to_owned(),
            "trimmed".to_owned()
        ])))
    );
}

#[test]
fn a_group_import_of_a_builtin_method_and_a_single_name_import_are_merged() {
    let imported = imported_for("use texts.String.{size}\nuse texts.String.trimmed\n");

    assert_eq!(
        imported.get("String"),
        Some(&Some(BTreeSet::from([
            "size".to_owned(),
            "trimmed".to_owned()
        ])))
    );
}

#[test]
fn a_group_import_of_a_builtin_type_imports_every_method_even_beside_a_method_import() {
    let imported = imported_for("use texts.String.size\nuse texts.{String}\n");
    assert_eq!(imported.get("String"), Some(&None));

    let imported = imported_for("use texts.{String}\nuse texts.String.size\n");
    assert_eq!(imported.get("String"), Some(&None));
}

#[test]
fn importing_a_non_builtin_symbol_imports_no_extend_methods() {
    let imported = imported_for("use texts.text_size\n");

    assert!(imported.is_empty());
}

#[test]
fn extend_blocks_of_a_builtin_type_are_forwarded_as_extend_blocks() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.size\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("one package forwarding one builtin extend method should not conflict");

    assert_eq!(declarations.len(), 1);
    let rendered = &declarations[0];
    // `self` is a reference, so the forwarder passes the receiver's address
    // rather than a copy that would become a second owner.
    assert!(rendered.starts_with(
        "extern \"c\" fn __ql_bridge_method_texts_String_size(receiver: *const String) -> Int"
    ));
    assert!(rendered.contains("extend String {\n    pub fn size(self) -> Int {\n"));
    assert!(rendered.contains("return __ql_bridge_method_texts_String_size(unsafe { &self })"));
}

#[test]
fn an_imported_extend_method_is_forwarded_as_a_value_too() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module =
        parse_source("use texts.String.size\n\nfn main() -> Int { return 0 }\n").unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.size\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        Some(&consumer_module),
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("forwarding one builtin extend method under its bare name should not conflict");

    assert_eq!(declarations.len(), 2);
    assert!(
        declarations[1].starts_with("fn size(bridge_receiver: String) -> Int {\n"),
        "the bare name needs a free forwarder, got: {}",
        declarations[1]
    );
    assert!(
        declarations[1]
            .contains("return __ql_bridge_method_texts_String_size(unsafe { &bridge_receiver })"),
        "the free forwarder calls the symbol the `extend` block calls, got: {}",
        declarations[1]
    );
}

#[test]
fn an_aliased_import_forwards_the_value_under_the_alias() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module =
        parse_source("use texts.String.{size as text_size}\n\nfn main() -> Int { return 0 }\n")
            .unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.{size as text_size}\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        Some(&consumer_module),
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("forwarding an aliased builtin extend method should not conflict");

    assert_eq!(declarations.len(), 2);
    assert!(
        declarations[1].starts_with("fn text_size(bridge_receiver: String) -> Int {\n"),
        "the alias is the name the consumer uses, got: {}",
        declarations[1]
    );
}

#[test]
fn a_consumer_definition_of_the_imported_name_is_not_forwarded_again() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module =
        parse_source("use texts.String.size\n\nfn size(text: String) -> Int {\n    return 1\n}\n")
            .unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.size\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        Some(&consumer_module),
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("the consumer's own definition is not a bridge conflict");

    assert_eq!(
        declarations.len(),
        1,
        "the consumer already declares that bare name, so only the `extend` block is rendered"
    );
}

#[test]
fn a_var_self_extend_method_forwarder_rebinds_a_writable_place() {
    let dependency_source = r#"
extend String {
    pub fn bump(var self, by: Int) -> Int {
        return by
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module =
        parse_source("use texts.String.bump\n\nfn main() -> Int { return 0 }\n").unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.bump\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        Some(&consumer_module),
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("forwarding a `var self` builtin extend method should not conflict");

    assert_eq!(declarations.len(), 2);
    assert!(
        declarations[1].starts_with("fn bump(bridge_receiver: String, by: Int) -> Int {\n"),
        "the receiver is a value parameter, got: {}",
        declarations[1]
    );
    assert!(
        declarations[1].contains("    var receiver_place: String = bridge_receiver\n"),
        "a `var self` method needs a writable place, got: {}",
        declarations[1]
    );
    assert!(
        declarations[1].contains(
            "return __ql_bridge_method_texts_String_bump(unsafe { &receiver_place }, by)"
        ),
        "the call passes that place and the regular parameters, got: {}",
        declarations[1]
    );
}

#[test]
fn extend_blocks_of_a_non_builtin_type_are_left_to_the_public_type_bridge() {
    let dependency_source = r#"
pub struct Counter { value: Int }

extend Counter {
    pub fn doubled(self) -> Int {
        return self.value * 2
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();

    collect_builtin_method_forwarders_for_test(
        "counters",
        Path::new("counters/qlang.toml"),
        &dependency_module,
        dependency_source,
        None,
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("a struct extend block is not a builtin extend block");

    assert!(declarations.is_empty());
}

#[test]
fn two_packages_extending_one_builtin_with_one_method_conflict() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        None,
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("the first package claims the extend method");
    let error = collect_builtin_method_forwarders_for_test(
        "more_texts",
        Path::new("more_texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        None,
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect_err("the second package's same-named extend method must conflict");

    let DependencyPublicExtendMethodBridgeError::DependencyConflict { symbol, owner } = error;
    assert_eq!(symbol, "String.size");
    assert_eq!(owner.package_name, "texts");
}

#[test]
fn a_builtin_extend_method_the_consumer_does_not_import_is_not_forwarded() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.trimmed\n");

    collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("not importing the method is not a conflict");

    assert!(declarations.is_empty());
}

#[test]
fn a_copied_signature_asks_for_the_type_the_dependency_imported() {
    let dependency_source = r#"
use std.option.Option as Option

extend String {
    pub fn first_byte(self) -> Option[Int] {
        return Option.None
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.first_byte\n");

    let required_types_by_module_path = collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("an imported return type should not conflict");

    // The dependency wrote `use std.option.Option as Option`, so the copied
    // signature spells `Option` and the consumer needs `std.option`'s
    // declaration of it -- keyed by the importing module's path, which is the
    // key the type declaration pass looks up.
    assert_eq!(
        required_types_by_module_path.get(&vec!["std".to_owned(), "option".to_owned()]),
        Some(&BTreeSet::from(["Option".to_owned()]))
    );
    assert_eq!(declarations.len(), 1);
}

#[test]
fn a_copied_signature_asks_for_the_type_the_dependency_declared() {
    let dependency_source = r#"
pub struct Byte {
    value: Int,
}

extend String {
    pub fn first_byte(self) -> Byte {
        return Byte { value: 42 }
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.first_byte\n");

    let required_types_by_module_path = collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("a declared return type should not conflict");

    // A type the dependency declares itself is keyed by the dependency's own
    // module import path, so the declaration is copied from that module.
    assert_eq!(
        required_types_by_module_path.get(&vec!["texts".to_owned()]),
        Some(&BTreeSet::from(["Byte".to_owned()]))
    );
    assert_eq!(declarations.len(), 1);
}

#[test]
fn a_copied_signature_asks_for_a_type_used_in_a_parameter_position_too() {
    let dependency_source = r#"
pub struct Byte {
    value: Int,
}

extend String {
    pub fn push_byte(self, byte: Byte) -> Int {
        return byte.value
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.push_byte\n");

    let required_types_by_module_path = collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("a declared parameter type should not conflict");

    assert_eq!(
        required_types_by_module_path.get(&vec!["texts".to_owned()]),
        Some(&BTreeSet::from(["Byte".to_owned()]))
    );
}

#[test]
fn a_copied_signature_of_a_builtin_only_type_asks_for_no_declaration() {
    let dependency_source = r#"
extend String {
    pub fn size(self) -> Int {
        return 42
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let mut owners_by_symbol = BTreeMap::<String, DependencyExternOwner>::new();
    let mut declarations = Vec::new();
    let imported = imported_for("use texts.String.size\n");

    let required_types_by_module_path = collect_builtin_method_forwarders_for_test(
        "texts",
        Path::new("texts/qlang.toml"),
        &dependency_module,
        dependency_source,
        Some(&imported),
        None,
        &mut owners_by_symbol,
        &mut declarations,
    )
    .expect("a builtin-only signature should not conflict");

    // `String` and `Int` are builtins the consumer already has, so the
    // bridge must not ask for a declaration of either.
    assert!(required_types_by_module_path.is_empty());
}
