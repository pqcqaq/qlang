use ql_borrowck::analyze_module as analyze_borrowck;
use ql_diagnostics::Diagnostic;
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

const PRELUDE: &str = r#"
struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        return
    }
}

fn leaf(stamp: Int) -> Leaf {
    let made: Leaf = Leaf { stamp: stamp }
    return made
}

struct Pair {
    first: Leaf,
    second: Leaf,
}

struct Inner {
    first: Leaf,
    second: Leaf,
}

struct Outer {
    inner: Inner,
    tag: Int,
}

struct Bundle {
    leaf: Leaf,
}

impl Drop for Bundle {
    fn drop(move self) -> Void {
        return
    }
}
"#;

fn diagnostic_messages(source: &str) -> Vec<String> {
    borrowck_diagnostics(source)
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

fn borrowck_diagnostics(source: &str) -> Vec<Diagnostic> {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);

    borrowck.diagnostics().to_vec()
}

fn analyze(body: &str) -> Vec<String> {
    diagnostic_messages(&format!("{PRELUDE}\nfn main() -> Int {{\n{body}\n}}\n"))
}

#[test]
fn allows_moving_one_field_out_of_a_struct_without_its_own_drop() {
    let diagnostics = analyze(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    return moved.stamp",
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn allows_using_the_remaining_fields_after_a_partial_move() {
    let diagnostics = analyze(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    let other: Int = p.second.stamp\n    \
         return moved.stamp + other",
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn allows_tuple_element_array_element_and_nested_field_moves() {
    let diagnostics = analyze(
        "    let t: (Leaf, Leaf) = (leaf(1), leaf(2))\n    \
         let a: Leaf = t[0]\n    \
         let items: [Leaf; 2] = [leaf(3), leaf(4)]\n    \
         let b: Leaf = items[1]\n    \
         let o: Outer = Outer { inner: Inner { first: leaf(5), second: leaf(6) }, tag: 7 }\n    \
         let c: Leaf = o.inner.first\n    \
         return a.stamp + b.stamp + c.stamp + o.tag",
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn allows_overwriting_a_field_after_moving_it_out() {
    let diagnostics = analyze(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    p.first = leaf(5)\n    return moved.stamp",
    );
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn rejects_moving_a_field_of_a_type_with_its_own_drop_implementation() {
    let diagnostics = analyze(
        "    let b: Bundle = Bundle { leaf: leaf(1) }\n    \
         let moved: Leaf = b.leaf\n    return moved.stamp",
    );
    assert_eq!(
        diagnostics.len(),
        1,
        "expected one diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics[0].contains("cannot move out"),
        "unexpected diagnostic: {diagnostics:?}"
    );
}

#[test]
fn rejects_moving_through_a_dynamic_index() {
    let diagnostics = analyze(
        "    let items: [Leaf; 2] = [leaf(1), leaf(2)]\n    \
         var i: Int = 0\n    let moved: Leaf = items[i]\n    return moved.stamp",
    );
    assert_eq!(
        diagnostics.len(),
        1,
        "expected one diagnostic, got {diagnostics:?}"
    );
    assert!(
        diagnostics[0].contains("cannot move out"),
        "unexpected diagnostic: {diagnostics:?}"
    );
}
