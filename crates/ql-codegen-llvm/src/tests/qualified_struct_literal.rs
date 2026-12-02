use super::*;

#[test]
fn emits_struct_literal_lowering_through_package_qualified_path() {
    let rendered = emit_library(
        r#"
use qual.S as S

pub struct S {
    slot: Int,
}

fn build() -> Int {
    let plain: S = S { slot: 1 }
    let qualified = qual.S { slot: plain.slot + 1 }
    return qualified.slot
}
"#,
    );

    assert!(
        !rendered.contains("could not resolve the struct type for this aggregate value"),
        "a package-qualified literal should resolve to the struct it names"
    );
    assert!(!rendered.contains("does not support field projection"));
}

#[test]
fn emits_struct_literal_lowering_through_module_alias_qualified_path() {
    let rendered = emit_library(
        r#"
use qual as imported

pub struct S {
    slot: Int,
}

fn build() -> Int {
    let value = imported.S { slot: 4 }
    return value.slot
}
"#,
    );

    assert!(
        !rendered.contains("could not resolve the struct type for this aggregate value"),
        "a literal qualified by an import alias should resolve to the struct it names"
    );
    assert!(!rendered.contains("does not support field projection"));
}

#[test]
fn emits_struct_literal_lowering_for_a_local_annotated_with_a_qualified_path() {
    let rendered = emit_library(
        r#"
use qual.S as S

pub struct S {
    slot: Int,
}

fn build() -> Int {
    let value: qual.S = qual.S { slot: 3 }
    return value.slot
}
"#,
    );

    assert!(
        !rendered.contains("does not support local type"),
        "a local annotated by a qualified path should resolve to the struct it names"
    );
    assert!(!rendered.contains("does not support field projection"));
}

#[test]
fn rejects_a_struct_literal_qualified_by_a_name_that_is_not_an_import() {
    let messages = emit_error(
        r#"
pub struct S {
    slot: Int,
}

fn main() -> Int {
    let value = other.S { slot: 1 }
    return value.slot
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            == "LLVM IR backend foundation could not resolve the struct type for this aggregate value"),
        "a qualifier that names no import must not resolve: {messages:?}"
    );
}

#[test]
fn keeps_enum_variant_literal_paths_resolving_to_their_enum() {
    let rendered = emit_library(
        r#"
enum Choice {
    Pick {
        slot: Int,
    },
}

fn build() -> Int {
    let picked = Choice.Pick { slot: 2 }
    match picked {
        Choice.Pick { slot } => {
            return slot
        }
    }
}
"#,
    );

    assert!(
        !rendered.contains("could not resolve the struct type for this aggregate value"),
        "an enum variant path must keep naming its enum"
    );
}
