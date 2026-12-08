use std::path::PathBuf;

use ql_parser::parse_source;

use super::*;

/// Installs the package-under-test bridge for one test unit shape.
fn install(
    package_name: &str,
    root_source_module: &Module,
    bridge_modules: &[PackageBridgeModule],
) -> RenderedDependencyBridgeItems {
    install_package_under_test_bridge(
        &PathBuf::from("app/qlang.toml"),
        PackageUnderTestBridgeInputs {
            package_name,
            root_source_module,
            bridge_modules,
            specialization_modules: &[],
        },
    )
    .unwrap_or_else(|_| panic!("package-under-test bridge install should succeed"))
}

#[test]
fn package_under_test_install_includes_function_type_dependencies() {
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

    let rendered = install("app", &root_source_module, &bridge_modules);

    assert_eq!(rendered.source_rewrites.len(), 0);
    let declarations = rendered.declarations;
    assert!(
        declarations.contains("const open: (Box) -> Int"),
        "the forwarded function must name its parameter type, got: {declarations}"
    );
    assert!(
        declarations.contains("pub struct Box"),
        "the type the forwarded signature mentions must be declared too, got: {declarations}"
    );
    // Section order: the type declaration pass runs before the function
    // forwarders so the signature resolves.
    assert!(
        declarations.find("pub struct Box").unwrap()
            < declarations.find("const open: (Box) -> Int").unwrap(),
        "types must be joined before the function forwarders, got: {declarations}"
    );
}

#[test]
fn package_under_test_install_includes_imported_method_forwarders() {
    let package_source = "pub struct Thing { value: Int }\nimpl Thing { pub fn peek(self) -> Int { return self.value } pub fn close(move self) -> Int { return 0 } }\n";
    let root_source_module =
        parse_source("use app.Thing as Thing\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);
    let declarations = rendered.declarations;

    assert!(
        declarations.contains("impl Thing {"),
        "method forwarders should declare the impl block the test module calls into, got: {declarations}"
    );
    assert!(
        declarations.contains("pub fn peek(self)"),
        "the forwarded impl must carry every method of an imported type, got: {declarations}"
    );
    assert!(
        declarations.contains("pub fn close(move self)"),
        "a consuming method is forwarded too, got: {declarations}"
    );
}

#[test]
fn package_under_test_install_skips_methods_of_types_the_test_never_imports() {
    let package_source = "pub struct Thing { value: Int }\nimpl Thing { pub fn peek(self) -> Int { return self.value } }\n";
    let root_source_module = parse_source("fn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);

    assert!(
        rendered.declarations.is_empty(),
        "nothing is imported, so nothing is forwarded, got: {}",
        rendered.declarations
    );
}

#[test]
fn package_under_test_install_skips_methods_of_generic_types() {
    let package_source =
        "pub struct Vec[T] { value: T }\nimpl[T] Vec[T] { pub fn len(self) -> Int { return 0 } }\n";
    let root_source_module =
        parse_source("use app.Vec as Vec\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);

    // The consumer imports `Vec` itself, so the generic `impl` block is mirrored
    // rather than forwarded per method: the consumer monomorphizes it for every
    // instantiation it uses.
    assert!(
        rendered.declarations.contains("impl[T] Vec[T] {"),
        "an imported generic type's methods are mirrored as one generic impl block, got: {}",
        rendered.declarations
    );
}

#[test]
fn package_under_test_install_includes_drop_forwarders() {
    let package_source = "pub struct Thing { value: Int }\nimpl Drop for Thing { fn drop(move self) -> Void { return } }\n";
    let root_source_module =
        parse_source("use app.Thing as Thing\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);

    assert!(
        rendered.declarations.contains("impl Drop for Thing"),
        "the forwarding impl is what makes the test module register a drop, got: {}",
        rendered.declarations
    );
    assert!(
        rendered.declarations.contains("__ql_bridge_drop_app_Thing"),
        "the forwarding impl calls the symbol the library exports, got: {}",
        rendered.declarations
    );
}

#[test]
fn package_under_test_install_includes_builtin_extend_method_forwarders() {
    let package_source =
        "extend String {\n    pub fn size(self) -> Int {\n        return 42\n    }\n}\n";
    let root_source_module =
        parse_source("use app.String.size\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);
    let declarations = rendered.declarations;
    // `use app.String.size` binds the method by its bare name as well as by
    // member, so the rendered declarations hold three sections in order: the
    // `extern "c"` symbol declaration, the forwarding `extend` block, and the
    // free forwarder that a bare `size(text)` names.
    let groups = declarations.split("\n\n").collect::<Vec<_>>();
    assert_eq!(
        groups.len(),
        3,
        "a package-under-test builtin `extend` method renders the extern declaration, the forwarding `extend` block and the bare-name forwarder, got: {declarations}"
    );
    assert!(
        groups[0].contains(
            "extern \"c\" fn __ql_bridge_method_app_String_size(receiver: *const String) -> Int"
        ),
        "the forwarder calls the symbol the library exports, got: {}",
        groups[0]
    );
    assert!(
        groups[1].contains("extend String {"),
        "the forwarder is an `extend` block on the same builtin receiver type, got: {}",
        groups[1]
    );
    assert!(
        groups[2].starts_with("fn size(bridge_receiver: String) -> Int {"),
        "the bare-name forwarder is a free function of the imported name, got: {}",
        groups[2]
    );
    assert!(
        groups[2]
            .contains("return __ql_bridge_method_app_String_size(unsafe { &bridge_receiver })"),
        "the bare-name forwarder calls the same exported symbol, got: {}",
        groups[2]
    );
}

/// A builtin `extend` method the test module never imports stays out of its
/// namespace, exactly as a dependency's does.
#[test]
fn package_under_test_install_skips_unimported_builtin_extend_methods() {
    let package_source =
        "extend String {\n    pub fn size(self) -> Int {\n        return 42\n    }\n}\n";
    let root_source_module = parse_source("fn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);

    assert!(
        rendered.declarations.is_empty(),
        "unimported builtin `extend` methods stay out of the test module's namespace, got: {}",
        rendered.declarations
    );
}

/// A package-under-test `extend String` method names types only this package
/// can see, and its copied signature lands in the test module. The test module
/// must be able to name them: the copied `extend` method used to spell `Byte`
/// with nothing behind it.
#[test]
fn package_under_test_install_includes_a_builtin_extend_method_type_dependency() {
    let package_source = "pub struct Byte {\n    value: Int,\n}\n\nextend String {\n    pub fn first_byte(self) -> Byte {\n        return Byte { value: 42 }\n    }\n}\n";
    let root_source_module =
        parse_source("use app.String.first_byte\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);
    let declarations = rendered.declarations;

    assert!(
        declarations.contains("-> Byte"),
        "the copied `extend` signature still spells the package's own type name, got: {declarations}"
    );
    assert!(
        declarations.contains("struct Byte"),
        "the test module needs the declaration the copied signature names, got: {declarations}"
    );
}

/// The five sections are joined in the order the package-under-test unit has
/// always used: types, functions, methods, `extend`, `impl Drop`. The order is
/// data (`PACKAGE_UNDER_TEST_DECLARATION_ORDER`) shared with the engine, so this
/// test pins the observed join against it.
#[test]
fn package_under_test_install_joins_sections_in_the_declared_order() {
    let package_source = "pub struct Thing {\n    value: Int,\n}\n\nimpl Thing {\n    pub fn peek(self) -> Int {\n        return self.value\n    }\n}\n\nimpl Drop for Thing {\n    fn drop(move self) -> Void {\n        return\n    }\n}\n\npub fn open(thing: Thing) -> Int {\n    return thing.value\n}\n\nextend String {\n    pub fn size(self) -> Int {\n        return 42\n    }\n}\n";
    let root_source_module = parse_source(
        "use app.Thing as Thing\nuse app.open as open\nuse app.String.size\n\nfn main() -> Int { return 0 }\n",
    )
    .unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);
    let declarations = rendered.declarations;
    let positions = [
        "pub struct Thing",
        "const open: (Thing) -> Int",
        "impl Thing {",
        "extend String {",
        "impl Drop for Thing",
    ]
    .map(|fragment| {
        declarations.find(fragment).unwrap_or_else(|| {
            panic!("expected `{fragment}` in the joined declarations, got: {declarations}")
        })
    });
    assert!(
        positions.windows(2).all(|pair| pair[0] < pair[1]),
        "sections must join as types, functions, methods, extend, drop, got: {declarations}"
    );
}

/// Enum variants of an imported package-under-test type are carried by the
/// copied declaration: the test unit patterns on them by name, so dropping the
/// variants would leave the bridge uncompilable.
#[test]
fn package_under_test_install_copies_enum_variants() {
    let package_source = "pub enum Kind {\n    Alpha,\n    Beta,\n}\n";
    let root_source_module =
        parse_source("use app.Kind as Kind\n\nfn main() -> Int { return 0 }\n").unwrap();
    let bridge_modules = [PackageBridgeModule {
        source: package_source.to_owned(),
        module: parse_source(package_source).unwrap(),
    }];

    let rendered = install("app", &root_source_module, &bridge_modules);
    let declarations = rendered.declarations;

    assert!(
        declarations.contains("pub enum Kind"),
        "the imported enum needs its declaration, got: {declarations}"
    );
    assert!(
        declarations.contains("Alpha") && declarations.contains("Beta"),
        "the copied declaration must keep every variant the test unit patterns on, got: {declarations}"
    );
}
