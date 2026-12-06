use super::*;

#[test]
fn interface_artifact_renderer_preserves_package_header_and_sources() {
    let rendered = render_interface_artifact(
        "app",
        &[
            ("src/lib.ql".to_owned(), "pub fn one() -> Int\n".to_owned()),
            ("src/extra.ql".to_owned(), "pub const two: Int\n".to_owned()),
        ],
    );

    assert_eq!(
        rendered,
        "// qlang interface v1\n// package: app\n\n// source: src/lib.ql\npub fn one() -> Int\n\n// source: src/extra.ql\npub const two: Int\n"
    );
}

#[test]
fn interface_artifact_records_trait_default_bodies_and_trait_impl_markers() {
    let rendered = render_interface_artifact(
        "dep",
        &[(
            "src/lib.ql".to_owned(),
            r#"
pub trait Named {
    fn name(self) -> Int {
        return 7
    }
}

pub struct Known {
    value: Int,
}

impl Named for Known {}
"#
            .to_owned(),
        )],
    );

    assert!(
        rendered
            .contains("pub trait Named {\n    fn name(self) -> Int {\n        return 7\n    }\n}"),
        "trait default body should travel in the artifact:\n{rendered}"
    );
    assert!(
        rendered.contains("impl Named for Known {}"),
        "a trait impl marker should be recorded even without public methods:\n{rendered}"
    );
}

#[test]
fn interface_artifact_records_restated_trait_impl_method_bodies() {
    let rendered = render_interface_artifact(
        "dep",
        &[(
            "src/lib.ql".to_owned(),
            r#"
pub trait Named {
    fn name(self) -> Int
}

pub struct Special {
    value: Int,
}

impl Named for Special {
    fn name(self) -> Int {
        return 9
    }
}
"#
            .to_owned(),
        )],
    );

    assert!(
        rendered.contains(
            "impl Named for Special {\n    fn name(self) -> Int {\n        return 9\n    }\n}"
        ),
        "a restated trait impl method should carry its body:\n{rendered}"
    );
}

#[test]
fn interface_artifact_keeps_signature_only_trait_methods() {
    let rendered = render_interface_artifact(
        "dep",
        &[(
            "src/lib.ql".to_owned(),
            r#"
pub trait Named {
    fn name(self) -> Int
}
"#
            .to_owned(),
        )],
    );

    assert!(
        rendered.contains("pub trait Named {\n    fn name(self) -> Int\n}"),
        "a declaration-only trait method keeps the historical v1 signature shape:\n{rendered}"
    );
}
