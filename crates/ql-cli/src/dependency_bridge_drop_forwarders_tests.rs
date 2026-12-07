use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use ql_parser::parse_source;

use super::*;
use crate::dependency_bridge_imports::collect_imported_dependency_externs;

/// The dependency interface a consumer sees: a destructor type, an aggregate
/// that only *holds* it, and a destructor type nothing references.
const DEPENDENCY_SOURCE: &str = "\
pub struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        return
    }
}

pub struct Holder {
    leaf: Leaf,
}

pub fn holder(stamp: Int) -> Holder {
    let leaf: Leaf = Leaf { stamp: stamp }
    let made: Holder = Holder { leaf: leaf }
    return made
}

pub struct Solo {
    mark: Int,
}

impl Drop for Solo {
    fn drop(move self) -> Void {
        return
    }
}
";

fn rendered_forwarders(
    root_source: &str,
    required_type_names: Option<&BTreeSet<String>>,
) -> Vec<String> {
    let module = parse_source(DEPENDENCY_SOURCE).unwrap();
    let root_module = parse_source(root_source).unwrap();
    let module_import_path = vec!["dep".to_owned()];
    let imports = collect_imported_dependency_externs(
        &root_module,
        &BTreeSet::from([module_import_path.clone()]),
    );
    let mut declarations = Vec::new();
    let mut owners_by_symbol = BTreeMap::new();

    collect_dependency_module_drop_forwarders(
        "dep",
        &PathBuf::from("dep/qlang.toml"),
        &module_import_path,
        &module,
        Some(&imports),
        required_type_names,
        &BTreeSet::new(),
        &mut owners_by_symbol,
        &mut declarations,
        &crate::dependency_bridge_public_type_renames::DependencyTypeRenames::empty(),
    );

    declarations
}

#[test]
fn aggregate_field_destructor_gets_a_forwarding_impl() {
    // 消费包只 import 了 `holder` 函数：`Holder` 与字段类型 `Leaf` 都是值桥接/
    // 声明闭包搬进来的，源码里没有 import `Leaf`。`Leaf` 的声明被搬进来却没有
    // 本地析构，字段析构会丢，所以也必须生成转发 impl。
    let required = BTreeSet::from(["Holder".to_owned()]);
    let declarations = rendered_forwarders("use dep.holder\n", Some(&required));

    assert!(
        declarations
            .iter()
            .any(|declaration| declaration.contains("__ql_bridge_drop_dep_Leaf")),
        "field destructor type should be forwarded: {declarations:?}"
    );
    assert!(
        declarations
            .iter()
            .any(|declaration| declaration.contains("impl Drop for Leaf")),
        "the consumer needs a local impl Drop for the copied field type: {declarations:?}"
    );
}

#[test]
fn imported_destructor_type_keeps_its_forwarding_impl() {
    // 直接 import 析构类型的旧路径不能回归。
    let declarations = rendered_forwarders("use dep.Leaf\n", None);

    assert!(
        declarations
            .iter()
            .any(|declaration| declaration.contains("__ql_bridge_drop_dep_Leaf")),
        "an imported destructor type should still be forwarded: {declarations:?}"
    );
}

#[test]
fn unreferenced_destructor_type_gets_no_forwarding_impl() {
    // `Solo` 既没有被 import，也不在必需类型的声明闭包里，它的声明不会进
    // 消费包，转发 impl 也就不能生成。
    let required = BTreeSet::from(["Holder".to_owned()]);
    let declarations = rendered_forwarders("use dep.holder\n", Some(&required));

    assert!(
        !declarations
            .iter()
            .any(|declaration| declaration.contains("__ql_bridge_drop_dep_Solo")),
        "an unreferenced destructor type should not be forwarded: {declarations:?}"
    );
}
