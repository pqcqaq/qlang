mod support;

use support::diagnostic_messages;

const FILE: &str = r#"
struct File {
    handle: Int,
}
"#;

fn source(body: &str) -> String {
    format!("{FILE}\n{body}")
}

#[test]
fn accepts_a_valid_drop_implementation() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn accepts_a_drop_implementation_that_calls_a_function() {
    let diagnostics = diagnostic_messages(&source(
        r#"
extern "c" {
    fn release(handle: Int) -> Int
}

impl Drop for File {
    fn drop(move self) -> Void {
        let status: Int = release(self.handle)
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn rejects_a_drop_implementation_without_a_drop_method() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec!["`Drop` requires exactly one method `fn drop(move self) -> Void`; this implementation declares none".to_string()]
    );
}

#[test]
fn rejects_a_drop_method_without_a_move_self_receiver() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec!["`drop` must take its value by `move self`".to_string()]
    );
}

#[test]
fn rejects_a_drop_method_with_a_parameter() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self, extra: Int) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec!["`drop` takes no parameters besides `self`".to_string()]
    );
}

#[test]
fn rejects_a_drop_method_that_returns_a_value() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Int {
        return 0
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, vec!["`drop` must return `Void`".to_string()]);
}

#[test]
fn rejects_a_drop_method_that_is_async() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    async fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, vec!["`drop` cannot be `async`".to_string()]);
}

#[test]
fn rejects_an_extra_method_in_a_drop_implementation() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }

    fn close(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec![
            "`Drop` has exactly one method `drop(move self)`, but this implementation also declares `close`"
                .to_string()
        ]
    );
}

#[test]
fn rejects_a_duplicate_drop_implementation() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec!["`File` already has a `Drop` implementation".to_string()]
    );
}

#[test]
fn rejects_a_drop_implementation_for_string() {
    let diagnostics = diagnostic_messages(
        r#"
impl Drop for String {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["`String` owns its memory in the caller: free it with `free_string` instead of implementing `Drop`".to_string()]
    );
}

#[test]
fn rejects_a_drop_implementation_for_a_builtin() {
    let diagnostics = diagnostic_messages(
        r#"
impl Drop for Int {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["builtin type `Int` cannot implement `Drop`".to_string()]
    );
}

#[test]
fn rejects_a_drop_implementation_for_a_generic_impl_block() {
    let diagnostics = diagnostic_messages(
        r#"
struct Wrapper[T] {
    value: T,
}

impl[T] Drop for Wrapper[T] {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["generic `Drop` implementations are not supported yet: `impl[T] Drop for ...` has no monomorphized destructor".to_string()]
    );
}

#[test]
fn rejects_redeclaring_the_drop_trait() {
    let diagnostics = diagnostic_messages(
        r#"
trait Drop {
    fn drop(move self) -> Void
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["`Drop` is a compiler-known trait and cannot be declared".to_string()]
    );
}

#[test]
fn rejects_using_drop_as_a_field_type() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder {
    value: Drop,
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(
        diagnostics,
        vec!["`Drop` is a trait, not a type; it may only appear in `impl Drop for X`".to_string()]
    );
}

#[test]
fn rejects_calling_the_destructor_by_name() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let file = File { handle: 1 }
    file.drop()
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec![
            "the destructor `drop` cannot be called; it runs automatically when the value leaves scope"
                .to_string()
        ]
    );
}

#[test]
fn rejects_an_inherent_method_named_drop_on_a_droppable_type() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

extend File {
    pub fn drop(self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(
        diagnostics,
        vec![
            "`File` implements `Drop`, so it cannot also declare an inherent method `drop`"
                .to_string()
        ]
    );
}

#[test]
fn still_allows_a_type_without_a_drop_implementation_to_declare_drop() {
    let diagnostics = diagnostic_messages(&source(
        r#"
extend File {
    pub fn drop(self) -> Void {
        return
    }
}

fn main() -> Int {
    let file = File { handle: 1 }
    file.drop()
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn a_destructor_answers_only_for_the_type_it_is_declared_for() {
    // `Holder[Int]`'s destructor describes how to destroy a `Holder[Int]`.
    // `Holder[U8]` is a different type of the same item, so it has no
    // destructor and is not destroyed; letting the one impl answer for both
    // would hand its `{ i64 }` body a `{ i8 }`.
    let diagnostics = diagnostic_messages(
        r#"
struct Holder[T] {
    tag: T,
}

impl Drop for Holder[Int] {
    fn drop(move self) -> Void {
        return
    }
}

fn observe() -> Int {
    let small: Holder[U8] = Holder { tag: 1 }
    return 0
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn a_concrete_destructor_still_answers_for_its_own_type() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder[T] {
    tag: T,
}

impl Drop for Holder[Int] {
    fn drop(move self) -> Void {
        return
    }
}

fn observe() -> Int {
    let exact: Holder[Int] = Holder { tag: 7 }
    return 0
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn two_instantiations_may_each_declare_a_destructor() {
    // The arguments are part of the key, so these are two destructors, not a
    // duplicate implementation of one.
    let diagnostics = diagnostic_messages(
        r#"
struct Holder[T] {
    tag: T,
}

impl Drop for Holder[Int] {
    fn drop(move self) -> Void {
        return
    }
}

impl Drop for Holder[Bool] {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics, Vec::<String>::new());
}

#[test]
fn one_instantiation_cannot_declare_its_destructor_twice() {
    let diagnostics = diagnostic_messages(
        r#"
struct Holder[T] {
    tag: T,
}

impl Drop for Holder[Int] {
    fn drop(move self) -> Void {
        return
    }
}

impl Drop for Holder[Int] {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("`Holder` already has a `Drop` implementation"));
}

#[test]
fn a_type_without_a_destructor_of_its_own_owns_through_its_fields() {
    // `Holder[T]` holds a `Cell`, which has a destructor, so a `Holder[Int]`
    // owns one even though `Holder` declares no `Drop` of its own. Which `T` is
    // does not matter: owning through a field is a property of the declaration.
    let diagnostics = diagnostic_messages(
        r#"
struct Cell {
    value: Int,
}

impl Drop for Cell {
    fn drop(move self) -> Void {
        return
    }
}

struct Holder[T] {
    cell: Cell,
    tag: T,
}

impl Holder[Int] {
    pub fn peek(self) -> Int {
        return self.cell.value
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("`Holder` owns a value with a destructor"));
    assert!(diagnostics[0].contains("and `peek` takes it by value"));
}

#[test]
fn rejects_a_by_value_self_receiver_on_a_drop_type() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

impl File {
    pub fn peek(self) -> Int {
        return self.handle
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("`File` owns a value with a destructor"));
    assert!(diagnostics[0].contains("and `peek` takes it by value"));
}

#[test]
fn rejects_a_by_value_self_receiver_that_forwards_to_a_move_self_method() {
    let diagnostics = diagnostic_messages(
        r#"
struct Owner {
    value: Int,
}

impl Drop for Owner {
    fn drop(move self) -> Void {
        return
    }
}

impl Owner {
    pub fn consume(move self) -> Int {
        return self.value
    }

    pub fn wrap(self) -> Int {
        return self.consume()
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("and `wrap` takes it by value"));
}

#[test]
fn rejects_a_by_value_self_receiver_on_a_type_that_owns_a_droppable_field() {
    let diagnostics = diagnostic_messages(
        r#"
struct Inner {
    counter: Int,
}

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Holder {
    inner: Inner,
}

impl Holder {
    pub fn peek(self) -> Int {
        return 7
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert_eq!(diagnostics.len(), 1);
    assert!(diagnostics[0].contains("`Holder` owns a value with a destructor"));
    assert!(diagnostics[0].contains("and `peek` takes it by value"));
}

#[test]
fn allows_move_self_and_var_self_receivers_on_a_drop_type() {
    let diagnostics = diagnostic_messages(&source(
        r#"
impl Drop for File {
    fn drop(move self) -> Void {
        return
    }
}

impl File {
    pub fn consume(move self) -> Int {
        return self.handle
    }

    pub fn peek(var self) -> Int {
        return self.handle
    }
}

fn main() -> Int {
    return 0
}
"#,
    ));

    assert_eq!(diagnostics, Vec::<String>::new());
}