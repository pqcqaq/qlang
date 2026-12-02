use super::{merge_sibling_modules, rewrite_module_alias_reads};

fn module(source: &str) -> ql_ast::Module {
    ql_parser::parse_source(source).expect("test source should parse")
}

#[test]
fn sibling_items_are_appended_after_the_target_items() {
    let target = "use asym.answer\n\nfn main() -> Int {\n    return answer()\n}\n";
    let sibling = "pub fn answer() -> Int {\n    return 42\n}\n";
    let merged = merge_sibling_modules(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
    )
    .expect("a sibling with items should be inlined");

    assert_eq!(
        merged,
        "use asym.answer\n\nfn main() -> Int {\n    return answer()\n}\n\n\
pub fn answer() -> Int {\n    return 42\n}\n"
    );
    assert_eq!(module(&merged).items.len(), 2);
}

#[test]
fn sibling_uses_are_hoisted_into_the_target_header() {
    let target = "fn main() -> Int {\n    return double_it(2)\n}\n";
    let sibling = "use sp.other.double_it\n\npub fn quadruple(value: Int) -> Int {\n    return double_it(value)\n}\n";
    let merged = merge_sibling_modules(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
    )
    .expect("a sibling with uses should be inlined");

    assert_eq!(
        merged,
        "use sp.other.double_it\nfn main() -> Int {\n    return double_it(2)\n}\n\n\
pub fn quadruple(value: Int) -> Int {\n    return double_it(value)\n}\n"
    );
    let merged_module = module(&merged);
    assert_eq!(merged_module.uses.len(), 1);
    assert_eq!(merged_module.items.len(), 2);
}

#[test]
fn the_sibling_package_declaration_is_dropped() {
    let target = "package probe.same\n\nfn main() -> Int {\n    return seven()\n}\n";
    let sibling = "package probe.same\n\npub fn seven() -> Int {\n    return 7\n}\n";
    let merged = merge_sibling_modules(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
    )
    .expect("a sibling with a package declaration should be inlined");

    let merged_module = module(&merged);
    assert_eq!(
        merged_module
            .package
            .as_ref()
            .map(|package| package.path.segments.clone()),
        Some(vec!["probe".to_owned(), "same".to_owned()])
    );
    assert_eq!(merged_module.items.len(), 2);
}

#[test]
fn duplicate_use_declarations_are_merged_once() {
    let target = "use std.fs.read\n\nfn main() -> Int {\n    return 0\n}\n";
    let sibling = "use std.fs.read\n\npub fn helper() -> Int {\n    return 1\n}\n";
    let merged = merge_sibling_modules(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
    )
    .expect("a sibling should be inlined");

    assert_eq!(module(&merged).uses.len(), 1);
}

#[test]
fn a_name_the_target_already_declares_is_not_inlined_twice() {
    let target =
        "fn value() -> Int {\n    return 1\n}\n\nfn main() -> Int {\n    return value()\n}\n";
    let sibling = "pub fn value() -> Int {\n    return 2\n}\n";
    assert_eq!(
        merge_sibling_modules(
            target,
            &module(target),
            &[(sibling.to_owned(), module(sibling))]
        ),
        None
    );
}

#[test]
fn a_package_without_siblings_is_left_alone() {
    let target = "fn main() -> Int {\n    return 0\n}\n";
    assert_eq!(merge_sibling_modules(target, &module(target), &[]), None);
}

#[test]
fn structs_consts_extend_blocks_and_generics_are_inlined_verbatim() {
    let target = "use t2.Point\nuse t2.LIMIT\n\nfn main() -> Int {\n    return 0\n}\n";
    let sibling = "\
pub struct Point {
    pub x: Int,
    pub y: Int,
}

pub const LIMIT: Int = 7

pub fn sum(value: Int) -> Int {
    return value + LIMIT
}

extend Point {
    pub fn total(self) -> Int {
        return self.x + self.y
    }
}
";
    let merged = merge_sibling_modules(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
    )
    .expect("types, consts and extend blocks should be inlined");

    let merged_module = module(&merged);
    assert_eq!(merged_module.items.len(), 5);
    assert!(merged.contains("pub struct Point {"));
    assert!(merged.contains("pub const LIMIT: Int = 7"));
    assert!(merged.contains("extend Point {"));
}

fn package_paths(segments: &[&str]) -> Vec<Vec<String>> {
    vec![segments.iter().map(|segment| segment.to_string()).collect()]
}

#[test]
fn a_module_alias_read_is_rewritten_to_the_bare_symbol() {
    let target = "use m2 as root\n\nfn main() -> Int {\n    return root.twice(3)\n}\n";
    let sibling = "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n";
    let rewritten = rewrite_module_alias_reads(
        target,
        &module(target),
        &[(sibling.to_owned(), module(sibling))],
        &package_paths(&["m2"]),
    )
    .expect("a module-alias read of a sibling symbol should be rewritten");

    assert_eq!(
        rewritten,
        "use m2 as root\n\nfn main() -> Int {\n    return twice(3)\n}\n"
    );
}

#[test]
fn a_qualified_read_of_a_symbol_no_sibling_declares_is_left_alone() {
    let target = "use m2 as root\n\nfn main() -> Int {\n    return root.other(3)\n}\n";
    let sibling = "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n";
    assert_eq!(
        rewrite_module_alias_reads(
            target,
            &module(target),
            &[(sibling.to_owned(), module(sibling))],
            &package_paths(&["m2"]),
        ),
        None
    );
}

#[test]
fn a_module_alias_of_another_package_is_left_alone() {
    let target = "use std.core as core\n\nfn main() -> Int {\n    return core.abs(1)\n}\n";
    let sibling = "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n";
    assert_eq!(
        rewrite_module_alias_reads(
            target,
            &module(target),
            &[(sibling.to_owned(), module(sibling))],
            &package_paths(&["m2"]),
        ),
        None
    );
}

#[test]
fn a_local_binding_that_shadows_the_alias_is_left_alone() {
    let target = "use m2 as root\n\nfn main() -> Int {\n    let root = thing()\n    return root.twice(3)\n}\n";
    let sibling = "pub fn twice(value: Int) -> Int {\n    return value * 2\n}\n";
    assert_eq!(
        rewrite_module_alias_reads(
            target,
            &module(target),
            &[(sibling.to_owned(), module(sibling))],
            &package_paths(&["m2"]),
        ),
        None
    );
}
