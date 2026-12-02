use super::*;

#[test]
fn gives_a_scalar_static_a_module_global() {
    let rendered = emit(
        r#"
static COUNT: Int = 0

fn bump() -> Int {
COUNT = COUNT + 1;
return COUNT
}

fn main() -> Int {
let first = bump()
let second = bump()
return first + second + COUNT
}
"#,
    );

    assert!(
        rendered.contains("@ql_test_module_0_COUNT = internal global i64 0"),
        "a scalar static should be one module global, got:\n{rendered}"
    );
    assert!(
        rendered
            .matches("load i64, ptr @ql_test_module_0_COUNT")
            .count()
            >= 3,
        "every read of the static should load the global, got:\n{rendered}"
    );
    let stores = rendered
        .lines()
        .filter(|line| {
            line.trim_start().starts_with("store i64 ")
                && line.contains("ptr @ql_test_module_0_COUNT")
        })
        .count();
    assert!(
        stores >= 1,
        "`COUNT = COUNT + 1` should store into the global, got:\n{rendered}"
    );
    assert!(
        !rendered.contains("%l0_COUNT"),
        "the static itself must have no stack slot:\n{rendered}"
    );
}

#[test]
fn a_scalar_static_has_no_alloca_and_no_storage_lifetime() {
    let rendered = emit(
        r#"
static READY: Bool = true

fn main() -> Int {
if READY {
    return 1
}
return 0
}
"#,
    );

    assert!(rendered.contains("@ql_test_module_0_READY = internal global i1 true"));
    assert!(
        !rendered.contains("alloca i1"),
        "a static place is a global, not a stack slot"
    );
    assert!(
        !rendered.contains("storage_live") && !rendered.contains("storage_dead"),
        "MIR storage statements are not lowered to IR, and a static has none anyway"
    );
}

#[test]
fn a_pub_static_is_an_external_definition() {
    let rendered = emit_library(
        r#"
pub static COUNT: Int = 7

pub fn read() -> Int {
return COUNT
}
"#,
    );

    assert!(
        rendered.contains("@ql_test_module_0_COUNT = global i64 7"),
        "a `pub static` must not be `internal`, got:\n{rendered}"
    );
}

#[test]
fn a_constant_initializer_still_folds_for_a_global() {
    let rendered = emit(
        r#"
const BASE: Int = 40
static LIMIT: Int = BASE + 2

fn main() -> Int {
return LIMIT
}
"#,
    );

    // The initializer folds to a literal, which is what lets the static own a
    // global at all; the *uses* of the static are loads, not copies of `42`.
    assert!(rendered.contains("@ql_test_module_1_LIMIT = internal global i64 42"));
    assert!(rendered.contains("load i64, ptr @ql_test_module_1_LIMIT"));
    assert!(!rendered.contains("add i64 40, 2"));
}

#[test]
fn a_static_without_a_constant_initializer_keeps_folding() {
    let rendered = emit(
        r#"
fn seed() -> Int {
return 9
}

static SEEDED: Int = seed()

fn main() -> Int {
return SEEDED
}
"#,
    );

    assert!(
        !rendered.contains("global i64"),
        "a static without a constant initializer has no storage object:\n{rendered}"
    );
    assert!(rendered.contains("call i64 @ql_test_module_0_seed()"));
}

/// A `static` used where the language requires a compile-time constant keeps
/// folding to its initializer: a match arm pattern here.
///
/// This is a documented restriction, not an oversight: a pattern is not an
/// expression and codegen needs its literal before emitting the dispatch, so a
/// static that a program mutates *and* also uses as a pattern reads its
/// initializer in the pattern position.
#[test]
fn a_static_used_as_a_pattern_still_folds_to_its_initializer() {
    let rendered = emit(
        r#"
static THRESHOLD: Int = 2

fn main() -> Int {
let value = 5
return match value {
    THRESHOLD => 1,
    _ => 0,
}
}
"#,
    );

    assert!(rendered.contains("@ql_test_module_0_THRESHOLD = internal global i64 2"));
    assert!(
        rendered.contains("icmp eq i64 %t1, 2"),
        "a pattern position still folds the static, got:\n{rendered}"
    );
    assert!(!rendered.contains("load i64, ptr @ql_test_module_0_THRESHOLD"));
}

#[test]
fn a_static_read_by_two_functions_shares_one_global() {
    let rendered = emit(
        r#"
static SHARED: Int = 3

fn first() -> Int {
return SHARED
}

fn second() -> Int {
return SHARED
}

fn main() -> Int {
return first() + second()
}
"#,
    );

    assert_eq!(
        rendered
            .matches("@ql_test_module_0_SHARED = internal global i64 3")
            .count(),
        1,
        "one static is one global:\n{rendered}"
    );
    assert_eq!(
        rendered
            .matches("load i64, ptr @ql_test_module_0_SHARED")
            .count(),
        2,
        "each reader loads the one global:\n{rendered}"
    );
}
