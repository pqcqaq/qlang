use super::*;

#[test]
fn extend_header_from_impl_header_retypes_the_trait_impl() {
    assert_eq!(
        extend_header_from_impl_header("impl Named for Known"),
        Some("extend Known".to_owned())
    );
    assert_eq!(
        extend_header_from_impl_header("impl[T] Named for Pair[T]"),
        Some("extend [T] Pair[T]".to_owned())
    );
    assert_eq!(
        extend_header_from_impl_header("impl[T: Named] Named for Pair[T]"),
        Some("extend [T: Named] Pair[T]".to_owned())
    );
    assert_eq!(extend_header_from_impl_header("impl for Known"), None);
    assert_eq!(
        extend_header_from_impl_header("impl Named for Pair[T] where T: Named"),
        None
    );
}

#[test]
fn render_impl_copy_keeps_restated_method_bodies_from_the_artifact() {
    let interface_contents = r#"pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

impl Named for Special {
    fn name(self) -> Int {
        return 9
    }
}"#;
    let module = parse_source(interface_contents).expect("interface source should parse");
    let impl_block = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Impl(impl_block) if impl_block.trait_ty.is_some() => Some(impl_block),
            _ => None,
        })
        .expect("trait impl should be parsed");

    let rendered = render_impl_copy(
        interface_contents,
        "impl Named for Special",
        impl_block,
        &BTreeSet::new(),
    );
    assert_eq!(
        rendered,
        "impl Named for Special {\n    fn name(self) -> Int {\n            return 9\n        }\n}"
    );
}

#[test]
fn render_impl_copy_skips_methods_the_consumer_already_spells() {
    let interface_contents = r#"impl Named for Special {
    fn name(self) -> Int {
        return 9
    }
}"#;
    let module = parse_source(interface_contents).expect("interface source should parse");
    let impl_block = module
        .items
        .iter()
        .find_map(|item| match &item.kind {
            ItemKind::Impl(impl_block) => Some(impl_block),
            _ => None,
        })
        .expect("impl should be parsed");

    let consumer_methods = BTreeSet::from(["name".to_owned()]);
    assert_eq!(
        render_impl_copy(
            interface_contents,
            "impl Named for Special",
            impl_block,
            &consumer_methods,
        ),
        "impl Named for Special {}"
    );
}

#[test]
fn inherited_default_bodies_skip_restated_and_consumer_methods() {
    let interface_contents = r#"pub trait Named {
    fn name(self) -> Int {
        return 7
    }

    fn twice(self) -> Int {
        return self.name() + self.name()
    }
}"#;
    let module = parse_source(interface_contents).expect("interface source should parse");
    let restated = BTreeSet::from(["twice".to_owned()]);

    let bodies = inherited_default_bodies(
        interface_contents,
        &module,
        "Named",
        &restated,
        &BTreeSet::new(),
    );
    assert_eq!(bodies.len(), 1);
    assert!(bodies.contains_key("name"));
    assert!(!bodies.contains_key("twice"));

    let consumer_methods = BTreeSet::from(["name".to_owned()]);
    assert!(
        inherited_default_bodies(
            interface_contents,
            &module,
            "Named",
            &restated,
            &consumer_methods
        )
        .is_empty()
    );
}

#[test]
fn render_extend_copy_emits_a_direct_default_body_copy() {
    let bodies = BTreeMap::from([(
        "twice".to_owned(),
        "fn twice(self) -> Int {\n        return self.name() + self.name()\n    }".to_owned(),
    )]);

    let rendered = render_extend_copy("impl Named for Known", &bodies)
        .expect("inherited default bodies should render an extend copy");
    assert_eq!(
        rendered,
        "extend Known {\n    fn twice(self) -> Int {\n            return self.name() + self.name()\n        }\n}"
    );
    assert!(!rendered.contains("dyn "));
    assert!(!rendered.contains("vtable"));
}

#[test]
fn render_block_renders_an_empty_marker_block() {
    assert_eq!(
        render_block("impl Named for Known", &[]),
        "impl Named for Known {}"
    );
}

#[test]
fn owned_public_traits_only_reports_public_declarations() {
    let module = parse_source(
        r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

trait Private {
    fn hidden(self) -> Int
}

pub struct Known {
    value: Int,
}
"#,
    )
    .expect("source should parse");

    let traits = owned_public_traits(&module);
    assert_eq!(traits.len(), 1);
    assert!(traits.contains_key("Named"));
}
