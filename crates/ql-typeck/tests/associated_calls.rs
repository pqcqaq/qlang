mod support;

use support::diagnostic_messages;

const USER_SOURCE: &str = r#"
struct User {
    id: Int,
}

impl User {
    pub fn from_id(id: Int) -> User {
        return User { id }
    }

    pub fn get_id(self) -> Int {
        return self.id
    }
}
"#;

#[test]
fn accepts_calling_an_associated_function_through_the_type_name() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{USER_SOURCE}
fn main() -> Int {{
    let user = User.from_id(1)
    return user.get_id()
}}
"#
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_an_unknown_associated_function() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{USER_SOURCE}
fn main() -> Int {{
    let user = User.from_nothing(1)
    return user.get_id()
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec!["unknown associated function `from_nothing` on type `User`".to_string()]
    );
}

#[test]
fn rejects_a_receiver_method_reached_through_the_type_name() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{USER_SOURCE}
fn main() -> Int {{
    return User.get_id()
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec!["unknown associated function `get_id` on type `User`".to_string()]
    );
}

#[test]
fn rejects_associated_function_arguments_that_do_not_match_the_parameters() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{USER_SOURCE}
fn main() -> Int {{
    let user = User.from_id("nope")
    return user.get_id()
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec!["call argument has type mismatch: expected `Int`, found `String`".to_string()]
    );
}

#[test]
fn rejects_associated_function_calls_with_the_wrong_arity() {
    let diagnostics = diagnostic_messages(&format!(
        r#"{USER_SOURCE}
fn main() -> Int {{
    let user = User.from_id(1, 2)
    return user.get_id()
}}
"#
    ));

    assert_eq!(
        diagnostics,
        vec!["expected 1 argument(s), found 2".to_string()]
    );
}

#[test]
fn accepts_associated_functions_declared_by_extend_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    id: Int,
}

extend User {
    pub fn zero() -> User {
        return User { id: 0 }
    }
}

fn main() -> Int {
    return User.zero().id
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_extend_block_receiver_methods_reached_through_the_type_name() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    id: Int,
}

extend User {
    pub fn get_id(self) -> Int {
        return self.id
    }
}

fn main() -> Int {
    return User.get_id()
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["unknown associated function `get_id` on type `User`".to_string()]
    );
}

#[test]
fn accepts_enum_variants_next_to_associated_functions() {
    let diagnostics = diagnostic_messages(
        r#"
enum Color {
    Red,
    Green,
}

impl Color {
    pub fn from_code(code: Int) -> Color {
        if code == 0 {
            return Color.Red
        }
        return Color.Green
    }
}

fn main() -> Int {
    let color = Color.from_code(0)
    return 0
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_unknown_enum_variants_while_associated_functions_stay_resolvable() {
    let diagnostics = diagnostic_messages(
        r#"
enum Color {
    Red,
}

impl Color {
    pub fn from_code(code: Int) -> Color {
        return Color.Red
    }
}

fn main() -> Int {
    let color = Color.Nope
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["unknown variant `Nope` in enum `Color`".to_string()]
    );
}

#[test]
fn reports_ambiguous_associated_functions_across_impl_blocks() {
    let diagnostics = diagnostic_messages(
        r#"
struct User {
    id: Int,
}

impl User {
    pub fn make() -> User {
        return User { id: 1 }
    }
}

impl User {
    pub fn make() -> User {
        return User { id: 2 }
    }
}

fn main() -> Int {
    let user = User.make()
    return user.id
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec![
            "ambiguous associated function `make` on type `User`; multiple matching functions found"
                .to_string()
        ]
    );
}
