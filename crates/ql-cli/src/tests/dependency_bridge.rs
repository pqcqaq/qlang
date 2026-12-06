use ql_parser::parse_source;

use crate::dependency_bridge_public_types::{
    dependency_public_struct_method_bridge_candidates, dependency_public_type_bridge_candidates,
    dependency_public_type_bridge_order,
};

#[test]
fn dependency_public_struct_method_bridge_candidates_include_trait_impl_methods() {
    let module = parse_source(
        r#"
pub trait Reader {
    fn read(self) -> Int
}

pub struct Box {
    value: Int,
}

impl Reader for Box {
    pub fn read(self) -> Int {
        return self.value
    }
}
"#,
    )
    .expect("source should parse");

    let methods = dependency_public_struct_method_bridge_candidates(&module, "Box");
    let read = methods
        .get("read")
        .expect("trait receiver method should be bridgeable");

    assert_eq!(methods.len(), 1);
    assert_eq!(read.name, "read");
    assert!(read.body.is_some());
}

#[test]
fn dependency_public_type_bridge_order_supports_public_enum_payload_dependencies() {
    let module = parse_source(
        r#"
pub struct Issue {
    code: Int,
}

pub enum Status {
    Ready,
    Failed(Issue),
}
"#,
    )
    .expect("source should parse");

    let candidates = dependency_public_type_bridge_candidates(&module);
    let ordered = dependency_public_type_bridge_order("Status", &candidates)
        .expect("enum payload dependency order should resolve");

    assert_eq!(ordered, vec!["Issue".to_owned(), "Status".to_owned()]);
}

#[test]
fn trait_default_method_bridge_renders_from_the_interface_artifact() {
    use super::support::TestDir;
    use crate::dependency_bridge_trait_default_methods::render_direct_dependency_trait_default_methods_quiet;
    use std::collections::BTreeMap;

    let dir = TestDir::new("ql-cli-trait-default-bridge");
    dir.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    dir.write(
        "dep/dep.qi",
        r#"// qlang interface v1
// package: dep

// source: src/lib.ql
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Known {
    value: Int,
}

impl Named for Known {}

pub fn make_known() -> Known
"#,
    );
    dir.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    let consumer_source = r#"use dep.make_known as make_known
use dep.Known as Known

fn main() -> Int {
    let known: Known = make_known()
    return known.name()
}
"#;
    let manifest_path = dir.path().join("app/qlang.toml");

    let rendered = render_direct_dependency_trait_default_methods_quiet(
        &manifest_path,
        consumer_source,
        &BTreeMap::new(),
    )
    .unwrap_or_else(|_| panic!("a new-format dependency artifact should bridge"));

    assert!(
        rendered.declarations.contains("pub trait Named"),
        "consumer should see the dependency trait declaration:\n{}",
        rendered.declarations
    );
    assert!(
        rendered.declarations.contains("impl Named for Known"),
        "consumer should see the dependency impl marker:\n{}",
        rendered.declarations
    );
    assert!(
        rendered
            .declarations
            .contains("extend Known {\n    fn name(self) -> Int {"),
        "consumer should get a direct default-body copy:\n{}",
        rendered.declarations
    );
}

#[test]
fn trait_default_method_bridge_ignores_a_legacy_interface_without_bodies() {
    use super::support::TestDir;
    use crate::dependency_bridge_trait_default_methods::render_direct_dependency_trait_default_methods_quiet;
    use std::collections::BTreeMap;

    let dir = TestDir::new("ql-cli-legacy-trait-default-bridge");
    dir.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    // The pre-M2-S3 artifact shape: trait methods are signatures only and a
    // trait `impl` leaves no record at all.
    dir.write(
        "dep/dep.qi",
        r#"// qlang interface v1
// package: dep

// source: src/lib.ql
pub trait Named {
    fn name(self) -> Int
}

pub struct Known {
    value: Int,
}

pub fn make_known() -> Known
"#,
    );
    dir.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    let consumer_source = r#"use dep.make_known as make_known
use dep.Known as Known

fn main() -> Int {
    let known: Known = make_known()
    return known.name()
}
"#;
    let manifest_path = dir.path().join("app/qlang.toml");

    let rendered = render_direct_dependency_trait_default_methods_quiet(
        &manifest_path,
        consumer_source,
        &BTreeMap::new(),
    )
    .unwrap_or_else(|_| panic!("a legacy v1 artifact must still load and bridge without error"));

    assert!(
        rendered.declarations.is_empty(),
        "a legacy artifact records no default bodies to mirror:\n{}",
        rendered.declarations
    );
}
