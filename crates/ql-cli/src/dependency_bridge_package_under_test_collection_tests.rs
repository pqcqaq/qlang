use std::path::PathBuf;

use ql_parser::parse_source;

use super::*;

#[test]
fn package_under_test_collection_includes_function_type_dependencies() {
    let package_source =
        "pub struct Box { value: Int }\npub fn open(box: Box) -> Int { return box.value }\n";
    let root_source_module = parse_source(
        "use app.open as open\n\nfn main() -> Int { return open(Box { value: 1 }) }\n",
    )
    .unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = match collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    ) {
        Ok(collected) => collected,
        Err(_) => panic!("package-under-test bridge collection should succeed"),
    };

    assert_eq!(collected.source_rewrites.len(), 0);
    assert_eq!(collected.function_forwarders.len(), 1);
    assert_eq!(collected.type_declarations.len(), 1);
    assert!(collected.function_forwarders[0].contains("const open: (Box) -> Int"));
    assert!(collected.type_declarations[0].contains("pub struct Box"));
}

#[test]
fn package_under_test_collection_includes_imported_method_forwarders() {
    let package_source = "pub struct Thing { value: Int }\nimpl Thing { pub fn peek(self) -> Int { return self.value } pub fn close(move self) -> Int { return 0 } }\n";
    let root_source_module =
        parse_source("use app.Thing as Thing\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    assert_eq!(collected.method_forwarders.len(), 2);
    assert!(
        collected.method_forwarders[0].contains("impl Thing {"),
        "method forwarders should declare the impl block the test module calls into"
    );
    assert!(
        collected
            .method_forwarders
            .iter()
            .any(|forwarder| forwarder.contains("pub fn peek(self)"))
    );
    assert!(
        collected
            .method_forwarders
            .iter()
            .any(|forwarder| forwarder.contains("pub fn close(move self)"))
    );
}

#[test]
fn package_under_test_collection_skips_methods_of_types_the_test_never_imports() {
    let package_source = "pub struct Thing { value: Int }\nimpl Thing { pub fn peek(self) -> Int { return self.value } }\n";
    let root_source_module = parse_source("fn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    assert!(collected.method_forwarders.is_empty());
}

#[test]
fn package_under_test_collection_skips_methods_of_generic_types() {
    let package_source =
        "pub struct Vec[T] { value: T }\nimpl[T] Vec[T] { pub fn len(self) -> Int { return 0 } }\n";
    let root_source_module =
        parse_source("use app.Vec as Vec\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    // The consumer imports `Vec` itself, so the generic `impl` block is mirrored
    // rather than forwarded per method: the consumer monomorphizes it for every
    // instantiation it uses.
    assert!(
        collected
            .method_forwarders
            .iter()
            .any(|forwarder| forwarder.contains("impl[T] Vec[T] {")),
        "an imported generic type's methods are mirrored as one generic impl block, got: {:?}",
        collected.method_forwarders
    );
}

#[test]
fn package_under_test_collection_includes_drop_forwarders() {
    let package_source = "pub struct Thing { value: Int }\nimpl Drop for Thing { fn drop(move self) -> Void { return } }\n";
    let root_source_module =
        parse_source("use app.Thing as Thing\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    assert_eq!(
        collected.drop_forwarders.len(),
        1,
        "a package-under-test type with a destructor needs the forwarding `impl Drop`"
    );
    assert!(
        collected.drop_forwarders[0].contains("impl Drop for Thing"),
        "the forwarding impl is what makes the test module register a drop"
    );
    assert!(
        collected.drop_forwarders[0].contains("__ql_bridge_drop_app_Thing"),
        "the forwarding impl calls the symbol the library exports"
    );
}

#[test]
fn package_under_test_collection_includes_builtin_extend_method_forwarders() {
    let package_source =
        "extend String {\n    pub fn size(self) -> Int {\n        return 42\n    }\n}\n";
    let root_source_module =
        parse_source("use app.String.size\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    // `use app.String.size` binds the method by its bare name as well as by
    // member, so the test module needs both the forwarding `extend` block and
    // the free forwarder a bare `size(text)` names.
    assert_eq!(
        collected.builtin_method_forwarders.len(),
        2,
        "a package-under-test builtin `extend` method needs the forwarding `extend` block and the bare-name forwarder"
    );
    assert!(
        collected.builtin_method_forwarders[0].contains(
            "extern \"c\" fn __ql_bridge_method_app_String_size(receiver: *const String) -> Int"
        ),
        "the forwarder calls the symbol the library exports, got: {}",
        collected.builtin_method_forwarders[0]
    );
    assert!(
        collected.builtin_method_forwarders[0].contains("extend String {"),
        "the forwarder is an `extend` block on the same builtin receiver type"
    );
    assert!(
        collected.builtin_method_forwarders[1]
            .starts_with("fn size(bridge_receiver: String) -> Int {"),
        "the bare-name forwarder is a free function of the imported name, got: {}",
        collected.builtin_method_forwarders[1]
    );
    assert!(
        collected.builtin_method_forwarders[1]
            .contains("return __ql_bridge_method_app_String_size(unsafe { &bridge_receiver })"),
        "the bare-name forwarder calls the same exported symbol, got: {}",
        collected.builtin_method_forwarders[1]
    );
}

/// A builtin `extend` method the test module never imports stays out of its
/// namespace, exactly as a dependency's does.
#[test]
fn package_under_test_collection_skips_unimported_builtin_extend_methods() {
    let package_source =
        "extend String {\n    pub fn size(self) -> Int {\n        return 42\n    }\n}\n";
    let root_source_module = parse_source("fn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    assert!(
        collected.builtin_method_forwarders.is_empty(),
        "unimported builtin `extend` methods stay out of the test module's namespace, got: {:?}",
        collected.builtin_method_forwarders
    );
}

/// A package-under-test `extend String` method names types only this package
/// can see, and its copied signature lands in the test module. The test module
/// must be able to name them: the copied `extend` method used to spell `Byte`
/// with nothing behind it.
#[test]
fn package_under_test_collection_includes_a_builtin_extend_method_type_dependency() {
    let package_source = "pub struct Byte {\n    value: Int,\n}\n\nextend String {\n    pub fn first_byte(self) -> Byte {\n        return Byte { value: 42 }\n    }\n}\n";
    let root_source_module =
        parse_source("use app.String.first_byte\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let collected = collect_package_under_test_bridge_items(
        "app",
        &PathBuf::from("app/qlang.toml"),
        &root_source_module,
        &bridge_modules,
        &[],
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge collection should succeed"));

    assert_eq!(
        collected.builtin_method_forwarders.len(),
        2,
        "`use app.String.first_byte` binds the method by member and by bare name"
    );
    assert!(
        collected
            .builtin_method_forwarders
            .iter()
            .any(|forwarder| forwarder.contains("-> Byte")),
        "the copied `extend` signature still spells the package's own type name, got: {:?}",
        collected.builtin_method_forwarders
    );
    assert!(
        collected
            .type_declarations
            .iter()
            .any(|declaration| declaration.contains("struct Byte")),
        "the test module needs the declaration the copied signature names, got: {:?}",
        collected.type_declarations
    );
}
