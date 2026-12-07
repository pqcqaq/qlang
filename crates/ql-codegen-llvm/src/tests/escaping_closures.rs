//! P2b1: escaping closures that capture no-destruct scalar values lower to a
//! 16-byte `{code, env}` value with an env-first callable thunk. Each closure
//! environment is allocated once and released by the container/local drop path.

use super::*;

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn assert_closure_env_shape(rendered: &str, envs: usize) {
    assert_eq!(
        count(rendered, "call ptr @malloc(i64 8)"),
        envs,
        "expected {envs} closure environment allocation(s):\n{rendered}"
    );
    assert!(
        count(rendered, "call void @free(ptr") >= envs,
        "expected the closure environment to be released:\n{rendered}"
    );
    assert!(
        rendered.contains("__callable_env(ptr %env"),
        "expected an env-first callable thunk:\n{rendered}"
    );
    assert!(!rendered.contains("cannot lower this capturing closure"));
}

#[test]
fn escaping_closure_returned_from_function_is_affine_env_first() {
    let rendered = emit(
        r#"
fn make_adder(n: Int) -> (Int) -> Int {
    return (x: Int) => x + n
}

fn main() -> Int {
    let f = make_adder(1)
    return f(41)
}
"#,
    );

    assert_closure_env_shape(&rendered, 1);
    assert!(rendered.contains("make_adder__closure0__callable_env"));
    assert!(rendered.contains("{ ptr, ptr }"));
}

#[test]
fn escaping_closure_stored_in_local_is_released_once() {
    let rendered = emit(
        r#"
fn main() -> Int {
    let k: Int = 1
    let f = (x: Int) => x + k
    let g = f
    return g(41)
}
"#,
    );

    assert_closure_env_shape(&rendered, 1);
    assert!(rendered.contains("store { ptr, ptr } %t4, ptr %l2__t0"));
}

#[test]
fn escaping_closure_passed_to_higher_order_function() {
    let rendered = emit(
        r#"
fn apply(f: (Int) -> Int, value: Int) -> Int {
    return f(value)
}

fn main() -> Int {
    let k: Int = 1
    let f = (x: Int) => x + k
    return apply(f, 41)
}
"#,
    );

    assert_closure_env_shape(&rendered, 1);
    assert!(count(&rendered, "__closure0__callable_env") >= 2);
}

#[test]
fn escaping_closure_stored_in_struct_field_is_released_by_container_drop() {
    let rendered = emit(
        r#"
struct Caller {
    f: (Int) -> Int,
}

fn main() -> Int {
    let k: Int = 1
    let s = Caller { f: (x: Int) => x + k }
    return (s.f)(41)
}
"#,
    );

    assert_closure_env_shape(&rendered, 1);
    assert!(rendered.contains("{ { ptr, ptr } }"));
}

#[test]
fn escaping_closure_stored_in_array_is_released_by_container_drop() {
    let rendered = emit(
        r#"
fn main() -> Int {
    let k: Int = 1
    let arr: [(Int) -> Int; 1] = [(x: Int) => x + k]
    return (arr[0])(41)
}
"#,
    );

    assert_closure_env_shape(&rendered, 1);
    assert!(rendered.contains("getelementptr"));
}

#[test]
fn reassigned_escaping_closure_replaces_environment() {
    let rendered = emit(
        r#"
fn main() -> Int {
    let k: Int = 1
    var f = (x: Int) => x + k
    f = (x: Int) => x + k + 1
    return f(40)
}
"#,
    );

    assert_closure_env_shape(&rendered, 2);
    assert!(rendered.contains("__closure0__callable_env"));
    assert!(rendered.contains("__closure1__callable_env"));
}
