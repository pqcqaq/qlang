use ql_borrowck::{analyze_module as analyze_borrowck, render_result};
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

const FILE: &str = r#"
struct File { handle: Int }

impl Drop for File {
    fn drop(move self) -> Void {
        let _ = release(self.handle)
        return
    }
}

extern "c" {
    fn release(handle: Int) -> Int
}
"#;

fn diagnostic_messages(source: &str) -> Vec<String> {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    borrowck
        .diagnostics()
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

fn rendered(source: &str) -> String {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    render_result(&borrowck, &mir)
}

#[test]
fn a_drop_type_is_moved_not_copied() {
    let source = format!(
        "{FILE}fn main() -> Int {{
    let file = File {{ handle: 1 }}
    let other = file
    return 0
}}"
    );
    let rendered = rendered(&source);

    assert!(
        rendered.contains("moved(move-drop)"),
        "binding a `Drop` value should move it:\n{rendered}"
    );
}

#[test]
fn using_a_drop_value_after_a_move_is_rejected() {
    let source = format!(
        "{FILE}fn main() -> Int {{
    let file = File {{ handle: 1 }}
    let other = file
    let third = file
    return 0
}}"
    );
    let messages = diagnostic_messages(&source);

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `file` was used after move")),
        "expected a use-after-move of a `Drop` value, got {messages:?}"
    );
}

#[test]
fn moving_a_field_out_of_a_drop_value_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { value: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Outer { inner: Inner }

impl Drop for Outer {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let outer = Outer { inner: Inner { value: 1 } }
    let inner = outer.inner
    return 0
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of field `inner` of `outer` because type `Outer` implements `Drop`"
        )),
        "expected a field-move rejection, got {messages:?}"
    );
}

#[test]
fn a_type_without_a_destructor_is_still_copied() {
    let messages = diagnostic_messages(
        r#"
struct Plain { value: Int }

fn main() -> Int {
    let plain = Plain { value: 1 }
    let other = plain
    let third = plain
    return third.value
}
"#,
    );

    assert!(
        messages.is_empty(),
        "a type without a destructor stays copyable, got {messages:?}"
    );
}

#[test]
fn passing_a_drop_value_to_a_function_moves_it() {
    let source = format!(
        "{FILE}fn consume(file: File) -> Int {{
    return file.handle
}}

fn main() -> Int {{
    let file = File {{ handle: 1 }}
    let result = consume(file)
    let third = file
    return result
}}"
    );
    let messages = diagnostic_messages(&source);

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `file` was used after move")),
        "passing a `Drop` value by value should move it, got {messages:?}"
    );
}

#[test]
fn a_destructor_may_read_its_own_fields() {
    let messages = diagnostic_messages(
        r#"
struct Pair { left: Int, right: Int }

impl Drop for Pair {
    fn drop(move self) -> Void {
        let first = self.left + 1
        let second = self.right + 1
        let total = first + second
        return
    }
}

fn main() -> Int {
    let pair = Pair { left: 1, right: 2 }
    return 0
}
"#,
    );

    assert!(
        messages.is_empty(),
        "a destructor must be able to read every field of its value, got {messages:?}"
    );
}

#[test]
fn a_move_self_method_consumes_its_receiver() {
    let messages = diagnostic_messages(
        r#"
struct Guard { tag: Int }

impl Drop for Guard {
    fn drop(move self) -> Void {
        return
    }
}

impl Guard {
    pub fn duplicate(move self) -> Guard {
        return Guard { tag: self.tag }
    }
}

fn main() -> Int {
    let first = Guard { tag: 1 }
    let second = first.duplicate()
    let third = first.duplicate()
    return 0
}
"#,
    );

    assert!(
        messages
            .iter()
            .any(|message| message.contains("local `first` was used after move")),
        "a `move self` receiver should be consumed, got {messages:?}"
    );
}

#[test]
fn a_copyable_field_may_be_read_out_of_a_drop_value() {
    let messages = diagnostic_messages(
        r#"
struct Guard { tag: Int }

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let guard = Guard { tag: 1 }
    let tag = guard.tag
    let other = guard.tag
    return tag + other
}
"#,
    );

    assert!(
        messages.is_empty(),
        "reading a copyable field twice must stay legal, got {messages:?}"
    );
}

#[test]
fn taking_the_address_of_a_drop_value_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Guard { tag: Int }

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let guard = Guard { tag: 1 }
    let escaped: *const Guard = unsafe { (&guard) as *const Guard }
    return unsafe { (*escaped).tag }
}
"#,
    );

    assert!(
        messages.iter().any(|message| message
            .contains("cannot take the address of a value of type `Guard`")
            && message.contains("because it has a destructor")),
        "a pointer into a droppable value can outlive it, got {messages:?}"
    );
}

#[test]
fn reading_a_copyable_field_through_a_droppable_one_is_not_a_move() {
    let messages = diagnostic_messages(
        r#"
struct Inner { tag: Int }
struct Outer { inner: Inner }

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let outer = Outer { inner: Inner { tag: 5 } }
    let tag = outer.inner.tag
    return tag
}
"#,
    );

    assert!(
        messages.is_empty(),
        "`outer.inner.tag` copies an `Int`; only moving the `Inner` out leaves a hole, got {messages:?}"
    );
}

#[test]
fn reading_a_scalar_out_of_a_droppable_field_of_a_plain_owner_is_not_a_move() {
    let messages = diagnostic_messages(
        r#"
struct Payload { tag: Int, raw: *mut U8 }

impl Drop for Payload {
    fn drop(move self) -> Void {
        return
    }
}

struct Boxed { payload: Payload, label: Int }

fn main() -> Int {
    let made: Payload = Payload { tag: 5, raw: none }
    let boxed: Boxed = Boxed { payload: made, label: 9 }
    let tag: Int = boxed.payload.tag
    return tag
}
"#,
    );

    assert!(
        messages.is_empty(),
        "`boxed.payload.tag` reads an `Int` through an owner that has no destructor; it copies, got {messages:?}"
    );
}
