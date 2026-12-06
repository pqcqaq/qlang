use ql_parser::parse_source;

use super::render_trait_default_method_forwarders;

const TRAIT_WITH_DEFAULT: &str = r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Thing { n: Int }

impl Named for Thing {
    fn name(self) -> Int { return self.n }
}
"#;

#[test]
fn renders_an_extend_block_for_an_omitted_default_method() {
    let rendered = render_trait_default_method_forwarders(TRAIT_WITH_DEFAULT);

    assert!(rendered.contains("extend Thing {"), "{rendered}");
    assert!(rendered.contains("fn loud(self) -> Int {"), "{rendered}");
    assert!(rendered.contains("return self.name() + 1"), "{rendered}");
    // A method the trait only declares has no body to provide, and the
    // implementation restates it, so neither is copied.
    assert!(!rendered.contains("fn name(self)"), "{rendered}");
}

#[test]
fn the_rendered_forwarder_parses_and_keeps_the_trait_in_scope() {
    let rendered = render_trait_default_method_forwarders(TRAIT_WITH_DEFAULT);
    let combined = format!("{TRAIT_WITH_DEFAULT}\n{rendered}\n\nfn main() -> Int {{ return 0 }}\n");

    let module = parse_source(&combined).expect("the forwarder parses");
    let extend = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ql_ast::ItemKind::Extend(extend) => Some(extend),
            _ => None,
        })
        .expect("an extend block was rendered");
    assert_eq!(extend.methods.len(), 1);
    assert_eq!(extend.methods[0].name, "loud");
}

#[test]
fn an_implementation_that_restates_the_method_gets_no_forwarder() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn loud(self) -> Int {
        return self.name() + 1
    }
}

struct Thing { n: Int }

impl Named for Thing {
    fn name(self) -> Int { return self.n }
    fn loud(self) -> Int { return self.n + 2 }
}
"#;

    assert_eq!(render_trait_default_method_forwarders(source), "");
}

#[test]
fn a_trait_without_default_bodies_gets_no_forwarder() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
}

struct Thing { n: Int }

impl Named for Thing {
    fn name(self) -> Int { return self.n }
}
"#;

    assert_eq!(render_trait_default_method_forwarders(source), "");
}

const GENERIC_TRAIT_WITH_DEFAULT: &str = r#"
trait Named {
    fn name(self) -> Int;
    fn label(self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] { value: T }

impl[T] Named for Pair[T] {
    fn name(self) -> Int { return 20 }
}
"#;

#[test]
fn renders_a_generic_extend_block_for_a_generic_impl() {
    let rendered = render_trait_default_method_forwarders(GENERIC_TRAIT_WITH_DEFAULT);

    // 泛型 impl 未重述的默认方法被按原泛型参数复制成 `extend [T] Pair[T]`，
    // 每个实例化接收者各得一份副本。
    assert!(rendered.contains("extend [T] Pair[T] {"), "{rendered}");
    assert!(rendered.contains("fn label(self) -> Int {"), "{rendered}");
    assert!(rendered.contains("return self.name() + 1"), "{rendered}");
    assert!(!rendered.contains("fn name(self)"), "{rendered}");
}

#[test]
fn renders_the_generic_parameter_bounds_on_the_forwarder() {
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn label(self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] { value: T }

impl[T: Named] Named for Pair[T] {
    fn name(self) -> Int { return 20 }
}
"#;

    let rendered = render_trait_default_method_forwarders(source);
    assert!(
        rendered.contains("extend [T: Named] Pair[T] {"),
        "{rendered}"
    );
}

#[test]
fn the_generic_forwarder_parses_and_keeps_the_trait_in_scope() {
    let rendered = render_trait_default_method_forwarders(GENERIC_TRAIT_WITH_DEFAULT);
    let combined =
        format!("{GENERIC_TRAIT_WITH_DEFAULT}\n{rendered}\n\nfn main() -> Int {{ return 0 }}\n");

    let module = parse_source(&combined).expect("the generic forwarder parses");
    let extend = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ql_ast::ItemKind::Extend(extend) => Some(extend),
            _ => None,
        })
        .expect("a generic extend block was rendered");
    assert_eq!(extend.generics.len(), 1);
    assert_eq!(extend.methods.len(), 1);
    assert_eq!(extend.methods[0].name, "label");
}

#[test]
fn a_generic_impl_over_a_non_type_parameter_target_gets_no_forwarder() {
    // `Box[Pair[T]]` 的实例化副本不是「方法名 + 实例化接收者类型」的直接对应，
    // forwarder 不复制，保留既有的清晰诊断而不是猜一个副本。
    let source = r#"
trait Named {
    fn name(self) -> Int;
    fn label(self) -> Int {
        return self.name() + 1
    }
}

struct Pair[T] { value: T }
struct Box[T] { value: T }

impl[T] Named for Box[Pair[T]] {
    fn name(self) -> Int { return 20 }
}
"#;

    assert_eq!(render_trait_default_method_forwarders(source), "");
}
