use super::*;

/// A transparent `type` alias is the very type it names, so the backend has to
/// dispatch on that target. These cases pin the shapes where the dispatch used to
/// see the alias itself and reject a program the type checker already accepted.
/// An opaque alias never reaches these sites: the checker keeps it nominal, so
/// `value.field` through one is an "unknown member" error, not a lowerings gap.

#[test]
fn emits_field_projection_through_an_aliased_parameter() {
    let rendered = emit_library(
        r#"
pub struct Item {
    value: Int,
}

type Other = Item

fn take(value: Other) -> Int {
    return value.value
}

fn build() -> Int {
    return take(Item { value: 42 })
}
"#,
    );

    assert!(
        !rendered.contains("does not support field projection"),
        "an aliased field projection must lower like the direct spelling"
    );
    assert!(
        !rendered.contains("cannot see through `type` alias"),
        "a transparent alias must expand at the projection site"
    );
}

#[test]
fn emits_field_projection_through_an_aliased_self_receiver() {
    let rendered = emit_library(
        r#"
pub struct Item {
    value: Int,
}

type Other = Item

impl Other {
    pub fn get(self) -> Int {
        return self.value
    }
}

fn build() -> Int {
    return Item { value: 42 }.get()
}
"#,
    );

    assert!(
        !rendered.contains("does not support field projection"),
        "an aliased `self` must project like the direct receiver"
    );
}

#[test]
fn emits_field_projection_through_an_aliased_array_element() {
    let rendered = emit_library(
        r#"
pub struct Item {
    value: Int,
}

type Other = Item

fn build() -> Int {
    let list: [Other; 1] = [Item { value: 42 }]
    let first: Other = list[0]
    return first.value
}
"#,
    );

    assert!(
        !rendered.contains("does not support field projection"),
        "an aliased element must project like the direct element"
    );
}

#[test]
fn emits_field_projection_through_an_aliased_pointer() {
    let rendered = emit_library(
        r#"
pub struct Item {
    value: Int,
}

type Other = Item

fn build() -> Int {
    let x: Other = Item { value: 42 }
    let p: *const Other = unsafe { &x }
    return unsafe { (*p).value }
}
"#,
    );

    assert!(
        !rendered.contains("does not support field projection"),
        "a dereferenced aliased pointer must project like the direct pointee"
    );
}

#[test]
fn emits_match_lowering_on_an_aliased_enum() {
    let rendered = emit_library(
        r#"
pub enum Color {
    Red,
    Green,
}

type Shade = Color

fn build() -> Int {
    let c: Shade = Color.Green
    return match c {
        Color.Red => 1,
        Color.Green => 42,
    }
}
"#,
    );

    assert!(
        !rendered.contains("does not support `match` lowering yet"),
        "`match` on an aliased enum must lower like the direct enum"
    );
}

#[test]
fn emits_match_lowering_with_a_struct_pattern_on_an_aliased_struct() {
    let rendered = emit_library(
        r#"
pub struct Point {
    x: Int,
    y: Int,
}

type Coord = Point

fn build() -> Int {
    let c: Coord = Point { x: 40, y: 2 }
    return match c {
        Point { x: 40, y } => y,
        _ => 0,
    }
}
"#,
    );

    assert!(
        !rendered.contains("does not support `match` lowering yet"),
        "a struct pattern on an aliased struct must lower like the direct struct"
    );
}

#[test]
fn emits_match_lowering_with_a_struct_pattern_on_an_aliased_enum_variant() {
    let rendered = emit_library(
        r#"
pub enum Shape {
    Circle {
        radius: Int,
    },
    Square {
        side: Int,
    },
}

type S = Shape

fn build() -> Int {
    let s: S = Shape.Circle { radius: 42 }
    return match s {
        Shape.Circle { radius } => radius,
        Shape.Square { side } => side,
    }
}
"#,
    );

    assert!(
        !rendered.contains("does not support `match` lowering yet"),
        "a struct pattern on an aliased enum must destructure the enum payload"
    );
}

#[test]
fn emits_a_struct_literal_whose_value_type_is_an_aliased_generic_struct() {
    let rendered = emit_library(
        r#"
pub struct Wrap[T] {
    inner: T,
}

type IntWrap = Wrap[Int]

fn build() -> Int {
    let w: IntWrap = Wrap { inner: 42 }
    return w.inner
}
"#,
    );

    assert!(
        !rendered.contains("could not resolve the struct type for this aggregate value"),
        "an aliased generic struct literal must resolve to its target"
    );
    assert!(
        !rendered.contains("does not support local type"),
        "an aliased generic local type must lower as its target"
    );
}

#[test]
fn emits_guards_and_string_matches_through_a_transparent_alias() {
    let rendered = emit_library(
        r#"
type Count = Int
type Text = String

fn build() -> Int {
    let n: Count = 42
    let guarded = match n {
        v if v == 42 => 42,
        _ => 0,
    }
    let s: Text = "hi"
    let matched = match s {
        "hi" => 1,
        _ => 0,
    }
    return guarded + matched
}
"#,
    );

    assert!(
        !rendered.contains("does not support `match` lowering yet"),
        "a guarded or string `match` on an aliased scalar must lower directly"
    );
}

#[test]
fn emits_the_same_projection_for_the_aliased_and_direct_spellings() {
    let aliased = emit_library(
        r#"
pub struct Item {
    value: Int,
}

type Other = Item

fn build(value: Other) -> Int {
    return value.value
}
"#,
    );
    let direct = emit_library(
        r#"
pub struct Item {
    value: Int,
}

fn build(value: Item) -> Int {
    return value.value
}
"#,
    );

    let project = |rendered: &str| {
        rendered
            .lines()
            .filter(|line| line.contains("getelementptr") || line.contains("load i64"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        project(&aliased),
        project(&direct),
        "an aliased projection must emit the direct spelling's address calculation"
    );
}
