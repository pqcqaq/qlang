use ql_parser::parse_source;

use super::*;

fn mirror_with_consumer(
    consumer_source: &str,
    dependency_source: &str,
    type_name: &str,
) -> Option<String> {
    let consumer_module = parse_source(consumer_source).unwrap();
    let dependency_module = parse_source(dependency_source).unwrap();
    // 泛型 `struct` 与泛型 `enum` 的镜像共用同一个入口，只差类型名与泛型参数名；
    // 参数列表在形态统一前先抽出来，避免两处各记一份。
    let generic_names = dependency_module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Struct(decl) if decl.name == type_name => Some(
                decl.generics
                    .iter()
                    .map(|generic| generic.name.clone())
                    .collect::<Vec<_>>(),
            ),
            ItemKind::Enum(decl) if decl.name == type_name => Some(
                decl.generics
                    .iter()
                    .map(|generic| generic.name.clone())
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .expect("dependency declares the type");
    render_dependency_generic_method_mirror_with_helpers(
        &consumer_module,
        &dependency_module,
        dependency_source,
        type_name,
        &generic_names,
    )
    .map(|mirror| mirror.block)
}

fn mirror(dependency_source: &str, struct_name: &str) -> Option<String> {
    mirror_with_consumer(
        "fn main() -> Int { return 0 }",
        dependency_source,
        struct_name,
    )
}

#[test]
fn generic_type_methods_are_mirrored_as_one_generic_impl_block() {
    let dependency_source = r#"
pub struct Vec[T] {
    store: *mut T,
    length: Int,
}

impl[T] Vec[T] {
    pub fn len(self) -> Int {
        return self.length
    }
}
"#;

    let rendered = mirror(dependency_source, "Vec").expect("generic method should be mirrored");

    assert_eq!(
        rendered,
        "impl[T] Vec[T] {\n    pub fn len(self) -> Int {\n        return self.length\n    }\n}"
    );
}

#[test]
fn generic_enum_associated_functions_are_mirrored_too() {
    // 泛型 `enum` 的 `impl[T]` 块与泛型 `struct` 走同一条镜像路径：关联函数
    // `Res.ok` 此前因为只镜像 struct 而完全找不到（消费者报 unknown variant）。
    let dependency_source = r#"
pub enum Res[T, E] {
    Ok(T),
    Err(E),
}

impl[T, E] Res[T, E] {
    pub fn ok(value: T, error: E) -> Res[T, E] {
        let _ = error
        return Res.Ok(value)
    }
}
"#;

    let rendered =
        mirror(dependency_source, "Res").expect("generic enum methods should be mirrored");

    assert!(rendered.contains("impl[T, E] Res[T, E]"));
    assert!(rendered.contains("pub fn ok(value: T, error: E) -> Res[T, E]"));
}

#[test]
fn generic_type_methods_skip_a_body_that_calls_dependency_locals() {
    let dependency_source = r#"
fn double(value: Int) -> Int {
    return value * 2
}

pub struct Slot[T] { length: Int }

impl[T] Slot[T] {
    pub fn len(self) -> Int {
        return self.length
    }

    pub fn doubled(self) -> Int {
        return double(self.length)
    }
}
"#;

    let rendered =
        mirror(dependency_source, "Slot").expect("the resolvable method should be mirrored");

    assert!(rendered.contains("pub fn len(self) -> Int"));
    assert!(!rendered.contains("pub fn doubled"));
}

#[test]
fn generic_type_methods_keep_a_body_that_reads_a_parameter() {
    let dependency_source = r#"
pub struct Slot[T] { length: Int }

impl[T] Slot[T] {
    pub fn with_value(self, value: Int) -> Int {
        return self.length + value
    }
}
"#;

    let rendered =
        mirror(dependency_source, "Slot").expect("a parameter name is not a dependency local");

    assert!(rendered.contains("pub fn with_value(self, value: Int) -> Int"));
}

#[test]
fn generic_type_methods_keep_a_by_value_generic_parameter() {
    let dependency_source = r#"
pub struct Slot[T] { length: Int }

impl[T] Slot[T] {
    pub fn with_value(self, value: T) -> Int {
        return self.length
    }
}
"#;

    let rendered = mirror(dependency_source, "Slot")
        .expect("the consumer monomorphizes a `T` parameter, so the method travels");

    assert!(rendered.contains("pub fn with_value(self, value: T) -> Int"));
}

#[test]
fn generic_type_methods_skip_an_impl_that_renames_the_generics() {
    let dependency_source = r#"
pub struct Slot[T] { length: Int }

impl[U] Slot[U] {
    pub fn len(self) -> Int {
        return self.length
    }
}
"#;

    assert_eq!(mirror(dependency_source, "Slot"), None);
}

#[test]
fn generic_type_methods_skip_a_concrete_impl_block() {
    let dependency_source = r#"
pub struct Slot[T] { length: Int }

impl Slot[Int] {
    pub fn len(self) -> Int {
        return self.length
    }
}
"#;

    assert_eq!(mirror(dependency_source, "Slot"), None);
}

#[test]
fn generic_type_methods_keep_the_consumer_own_definition() {
    let dependency_source = r#"
pub struct Slot[T] { length: Int }

impl[T] Slot[T] {
    pub fn len(self) -> Int {
        return self.length
    }

    pub fn read(self) -> Int {
        return self.length
    }
}
"#;
    let consumer_source = r#"
impl Slot[Int] {
    pub fn len(self) -> Int {
        return 1
    }
}

fn main() -> Int {
    return 0
}
"#;

    let rendered = mirror_with_consumer(consumer_source, dependency_source, "Slot")
        .expect("the method the consumer does not declare should be mirrored");

    assert!(rendered.contains("pub fn read(self) -> Int"));
    assert!(!rendered.contains("pub fn len"));
}

#[test]
fn generic_type_methods_keep_an_associated_function() {
    let dependency_source = r#"
pub struct Bag[T] { length: Int, capacity: Int }

impl[T] Bag[T] {
    pub fn new(capacity: Int) -> Bag[T] {
        return Bag { length: 0, capacity: capacity }
    }

    pub fn len(self) -> Int {
        return self.length
    }
}
"#;

    let rendered = mirror(dependency_source, "Bag")
        .expect("an associated function is mirrored into the same block");

    assert!(rendered.contains("pub fn new(capacity: Int) -> Bag[T]"));
    assert!(rendered.contains("pub fn len(self) -> Int"));
}

#[test]
fn generic_type_methods_keep_an_import_the_consumer_also_binds() {
    let dependency_source = r#"
use std.memory.alloc_bytes as alloc_bytes

pub struct Bag[T] { store: *mut T }

impl[T] Bag[T] {
    pub fn make(capacity: Int) -> Bag[T] {
        let block: *mut U8 = alloc_bytes(capacity)
        let store: *mut T = block as *mut T
        return Bag { store: store }
    }
}
"#;

    let rendered = mirror_with_consumer(
        "use std.memory.alloc_bytes as alloc_bytes\n\nfn main() -> Int { return 0 }",
        dependency_source,
        "Bag",
    )
    .expect("the consumer binds the same import, so the call still resolves");

    assert!(rendered.contains("pub fn make(capacity: Int) -> Bag[T]"));

    assert_eq!(
        mirror(dependency_source, "Bag"),
        None,
        "a consumer that binds nothing would resolve `alloc_bytes` to no name"
    );
}
