use std::collections::{BTreeMap, BTreeSet};

use ql_parser::parse_source;

use super::*;

#[test]
fn module_method_forwarders_cover_an_impl_associated_function() {
    let dependency_source = r#"
pub struct Box { value: Int }

impl Box {
    pub fn make(value: Int) -> Box {
        return Box { value: value }
    }

    pub fn read(self) -> Int {
        return self.value
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module = parse_source("use dep.Box\nuse dep.Box.make as make_box\n").unwrap();
    let module_import_path = dependency_interface_module_import_path("dep", &dependency_module);
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    required_types_by_module_path
        .entry(module_import_path.clone())
        .or_default()
        .insert("Box".to_owned());
    let mut discovered_required_types = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();

    collect_dependency_module_public_method_forwarders(
        "dep",
        &dependency_module,
        dependency_source,
        &consumer_module,
        &required_types_by_module_path,
        &mut discovered_required_types,
        &mut forwarders,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        &std::collections::BTreeSet::new(),
    );

    let rendered = forwarders.join("\n\n");
    // The associated function crosses twice: as the `impl` block member
    // `Box.make(...)` resolves against, and as the local name a renamed use
    // calls directly.
    assert!(
        rendered.contains("extern \"c\" fn __ql_bridge_method_dep_Box_make(value: Int) -> Box")
    );
    assert!(rendered.contains("impl Box {\n    pub fn make(value: Int) -> Box {"));
    assert!(rendered.contains("const make_box: (Int) -> Box = __ql_bridge_method_dep_Box_make"));
    // The receiver-bearing sibling still crosses as its member forwarder only.
    assert!(rendered.contains("pub fn read(self) -> Int"));
    assert!(!rendered.contains("const read"));
}

#[test]
fn module_method_forwarders_follow_required_type_dependencies() {
    let dependency_source = r#"
pub struct Box { value: Int }
pub struct Label { value: Int }

impl Box {
    pub fn label(self) -> Label {
        return Label { value: self.value }
    }
}

impl Label {
    pub fn read(self) -> Int {
        return self.value
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module = parse_source("fn main() -> Int { return 0 }").unwrap();
    let module_import_path = dependency_interface_module_import_path("dep", &dependency_module);
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    required_types_by_module_path
        .entry(module_import_path.clone())
        .or_default()
        .insert("Box".to_owned());
    let mut discovered_required_types = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();

    collect_dependency_module_public_method_forwarders(
        "dep",
        &dependency_module,
        dependency_source,
        &consumer_module,
        &required_types_by_module_path,
        &mut discovered_required_types,
        &mut forwarders,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(
        discovered_required_types.get(&module_import_path),
        Some(&BTreeSet::from(["Label".to_owned()]))
    );
    assert_eq!(forwarders.len(), 2);
    let rendered = forwarders.join("\n\n");
    assert!(rendered.contains("pub fn label(self) -> Label"));
    assert!(rendered.contains("pub fn read(self) -> Int"));
}

/// A mirrored generic block is not a leaf: its signatures can name another
/// generic type of the same module, and the consumer only ever writes the outer
/// one (`held.pair_value().first_value()`). The other type's block has to be
/// rendered too, which is what the walk of the block's method signatures is for.
#[test]
fn module_method_forwarders_follow_generic_type_dependencies_of_a_mirror() {
    let dependency_source = r#"
pub struct Pair[T] {
    first: T,
    second: Int,
}

pub struct Holder[T] {
    pair: Pair[T],
}

impl[T] Holder[T] {
    pub fn pair_value(self) -> Pair[T] {
        return self.pair
    }
}

impl[T] Pair[T] {
    pub fn first_value(self) -> T {
        return self.first
    }
}
"#;
    let dependency_module = parse_source(dependency_source).unwrap();
    let consumer_module =
        parse_source("use dep.Holder as Holder\n\nfn main() -> Int { return 0 }").unwrap();
    let module_import_path = dependency_interface_module_import_path("dep", &dependency_module);
    let mut required_types_by_module_path = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    required_types_by_module_path
        .entry(module_import_path.clone())
        .or_default()
        .insert("Holder".to_owned());
    let mut discovered_required_types = BTreeMap::<Vec<String>, BTreeSet<String>>::new();
    let mut forwarders = Vec::new();

    collect_dependency_module_public_method_forwarders(
        "dep",
        &dependency_module,
        dependency_source,
        &consumer_module,
        &required_types_by_module_path,
        &mut discovered_required_types,
        &mut forwarders,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
        &std::collections::BTreeSet::new(),
    );

    assert_eq!(
        discovered_required_types.get(&module_import_path),
        Some(&BTreeSet::from(["Pair".to_owned()])),
        "the mirrored return type should become a required type"
    );
    let rendered = forwarders.join("\n\n");
    assert!(
        rendered.contains("impl[T] Holder[T] {"),
        "the imported type is mirrored, got: {rendered}"
    );
    assert!(
        rendered.contains("impl[T] Pair[T] {")
            && rendered.contains("pub fn first_value(self) -> T"),
        "the type only a mirrored signature names is mirrored too, got: {rendered}"
    );
}
