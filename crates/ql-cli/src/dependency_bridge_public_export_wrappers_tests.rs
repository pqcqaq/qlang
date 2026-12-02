use super::*;

#[test]
fn export_wrappers_include_public_free_functions() {
    let source = "pub fn add(value: Int) -> Int { return value + 1 }\n";

    let wrappers = render_public_dependency_function_export_wrappers_for_package("dep", source);

    assert!(wrappers.contains("extern \"c\" pub fn __ql_bridge_dep_add"));
    assert!(wrappers.contains("return add(value)"));
}

#[test]
fn export_wrappers_include_public_receiver_methods() {
    let source = r#"
pub struct Box { value: Int }

impl Box {
    pub fn read(self) -> Int {
        return self.value
    }
}
"#;

    let wrappers = render_public_dependency_function_export_wrappers_for_package("dep", source);

    assert!(wrappers.contains("extern \"c\" pub fn __ql_bridge_method_dep_Box_read"));
    // A `self` receiver is a reference, so the bridge hands the callee the
    // caller's place instead of a copy that would own it.
    assert!(wrappers.contains("(receiver: *const Box) -> Int"));
    assert!(wrappers.contains("return unsafe { (*receiver).read() }"));
}

#[test]
fn export_wrappers_take_a_mutable_receiver_by_pointer() {
    let source = r#"
pub struct Box { value: Int }

impl Box {
    pub fn bump(var self) -> Int {
        self.value = self.value + 1
        return self.value
    }
}
"#;

    let wrappers = render_public_dependency_function_export_wrappers_for_package("dep", source);

    // A `var self` method writes the caller's place, so the bridge must pass
    // that place rather than a copy the callee would write and discard.
    assert!(wrappers.contains("(receiver: *mut Box) -> Int"));
    assert!(wrappers.contains("var bridge_receiver = receiver"));
    assert!(wrappers.contains("return unsafe { (*bridge_receiver).bump() }"));
}

#[test]
fn export_wrappers_take_a_move_receiver_by_value() {
    let source = r#"
pub struct Box { value: Int }

impl Box {
    pub fn into_value(move self) -> Int {
        return self.value
    }
}
"#;

    let wrappers = render_public_dependency_function_export_wrappers_for_package("dep", source);

    // Only a `move self` receiver owns the value, so only it still crosses by
    // value.
    assert!(wrappers.contains("(receiver: Box) -> Int"));
    assert!(wrappers.contains("return receiver.into_value()"));
}
