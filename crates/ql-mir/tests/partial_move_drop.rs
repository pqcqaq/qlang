use ql_hir::lower_module as lower_hir;
use ql_mir::{
    CleanupKind, Constant, LocalId, MirBody, MirModule, Operand, Place, ProjectionElem, Rvalue,
    StatementKind, lower_module as lower_mir, render_module,
};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

/// One `Leaf` with a destructor plus the containers the tests move leaves out
/// of: a struct with two leaves, a nested struct, a tuple, a fixed array, a
/// generic box, and a struct whose field carries its own destructor.
const PRELUDE: &str = r#"
struct Leaf {
    stamp: Int,
}

impl Drop for Leaf {
    fn drop(move self) -> Void {
        return
    }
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

struct Box[T] {
    value: T,
    marker: Leaf,
}

struct Whole {
    handle: Int,
}

impl Drop for Whole {
    fn drop(move self) -> Void {
        return
    }
}

struct Wrapped {
    own: Whole,
    leaf: Leaf,
}

fn leaf(stamp: Int) -> Leaf {
    let made: Leaf = Leaf { stamp: stamp }
    return made
}
"#;

fn mir(source: &str) -> (MirModule, String) {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let mir = lower_mir(&hir, &resolution);
    let rendered = render_module(&mir, &hir);
    (mir, rendered)
}

fn body_named<'a>(mir: &'a MirModule, name: &str) -> &'a MirBody {
    mir.bodies()
        .iter()
        .map(|id| mir.body(*id))
        .find(|body| body.name == name)
        .unwrap_or_else(|| panic!("expected MIR body named `{name}`"))
}

fn with_main(body: &str) -> String {
    format!("{PRELUDE}\nfn main() -> Int {{\n{body}\n}}\n")
}

fn local_named(body: &MirBody, name: &str) -> LocalId {
    body.local_ids()
        .find(|local| body.local(*local).name == name)
        .unwrap_or_else(|| panic!("expected a local named `{name}`"))
}

/// The `true`/`false` stores this body makes to `flag`, in block order. The
/// dispatch order does not matter for these assertions: every test only cares
/// whether the flag is cleared once and whether it was ever restored.
fn flag_stores(body: &MirBody, flag: LocalId) -> Vec<bool> {
    let mut values = Vec::new();
    for block in body.block_ids() {
        for statement in &body.block(block).statements {
            let StatementKind::Assign { place, value } = &body.statement(*statement).kind else {
                continue;
            };
            if *place != Place::local(flag) {
                continue;
            }
            let Rvalue::Use(Operand::Constant(Constant::Bool(value))) = value else {
                continue;
            };
            values.push(*value);
        }
    }
    values
}

fn index_projection(place: &Place) -> Option<u64> {
    let Some(ProjectionElem::Index(operand)) = place.projections.first() else {
        return None;
    };
    let Operand::Constant(Constant::Integer { value, .. }) = &**operand else {
        return None;
    };
    value.parse().ok()
}

#[test]
fn a_struct_with_two_owning_fields_is_tracked_per_leaf_and_not_whole() {
    let source = with_main(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let pair = local_named(main, "p");

    let parts = main.partial_drops(pair);
    assert_eq!(parts.len(), 2, "one leaf per owning field:\n{rendered}");
    assert_eq!(
        parts[0].place.projections,
        vec![ProjectionElem::Field("first".into())]
    );
    assert_eq!(
        parts[1].place.projections,
        vec![ProjectionElem::Field("second".into())]
    );
    assert_ne!(parts[0].flag, parts[1].flag);
    assert!(
        main.drop_flag(pair).is_none(),
        "a per-leaf local must not also carry a whole-value drop flag"
    );

    let drop_parts = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.drops.iter())
        .filter(|cleanup| {
            matches!(&main.cleanup(**cleanup).kind, CleanupKind::DropPart { place, .. } if place.base == pair)
        })
        .count();
    assert_eq!(drop_parts, 2, "both leaves are registered on the scope");
    let whole_drops = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.drops.iter())
        .filter(|cleanup| {
            matches!(&main.cleanup(**cleanup).kind, CleanupKind::Drop { local } if *local == pair)
        })
        .count();
    assert_eq!(whole_drops, 0, "the pair itself is never dropped whole");
}

#[test]
fn moving_one_field_clears_only_that_leafs_flag() {
    let source = with_main(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let pair = local_named(main, "p");
    let parts = main.partial_drops(pair);

    assert_eq!(
        flag_stores(main, parts[0].flag),
        vec![true, false],
        "the moved leaf is initialized and then cleared:\n{rendered}"
    );
    assert_eq!(
        flag_stores(main, parts[1].flag),
        vec![true],
        "the leaf that stays in place is never cleared:\n{rendered}"
    );
}

#[test]
fn array_elements_are_tracked_by_constant_index() {
    let source = with_main(
        "    let items: [Leaf; 2] = [leaf(1), leaf(2)]\n    \
         let moved: Leaf = items[0]\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");

    let parts = main.partial_drops(items);
    assert_eq!(parts.len(), 2, "one leaf per element:\n{rendered}");
    assert_eq!(index_projection(&parts[0].place), Some(0));
    assert_eq!(index_projection(&parts[1].place), Some(1));
    assert_eq!(
        flag_stores(main, parts[0].flag),
        vec![true, false],
        "moving `items[0]` clears the first element's flag:\n{rendered}"
    );
    assert_eq!(flag_stores(main, parts[1].flag), vec![true]);
}

#[test]
fn tuple_elements_are_tracked_by_constant_index() {
    let source = with_main(
        "    let t: (Leaf, Leaf) = (leaf(1), leaf(2))\n    \
         let moved: Leaf = t[0]\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let tuple = local_named(main, "t");

    let parts = main.partial_drops(tuple);
    assert_eq!(parts.len(), 2, "one leaf per element:\n{rendered}");
    assert_eq!(index_projection(&parts[0].place), Some(0));
    assert_eq!(index_projection(&parts[1].place), Some(1));
}

#[test]
fn a_nested_field_keeps_its_two_segment_path() {
    let source = with_main(
        "    let o: Outer = Outer { inner: Inner { first: leaf(1), second: leaf(2) }, tag: 7 }\n    \
         let moved: Leaf = o.inner.first\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let outer = local_named(main, "o");

    let parts = main.partial_drops(outer);
    assert_eq!(parts.len(), 2, "one leaf per owning field:\n{rendered}");
    assert_eq!(
        parts[0].place.projections,
        vec![
            ProjectionElem::Field("inner".into()),
            ProjectionElem::Field("first".into())
        ]
    );
    assert_eq!(
        parts[1].place.projections,
        vec![
            ProjectionElem::Field("inner".into()),
            ProjectionElem::Field("second".into())
        ]
    );
}

#[test]
fn overwriting_a_moved_field_restores_its_leaf_flag() {
    let source = with_main(
        "    let p: Pair = Pair { first: leaf(1), second: leaf(2) }\n    \
         let moved: Leaf = p.first\n    p.first = leaf(5)\n    return moved.stamp",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let pair = local_named(main, "p");
    let parts = main.partial_drops(pair);

    assert_eq!(
        flag_stores(main, parts[0].flag),
        vec![true, false, true],
        "the store brings the overwritten leaf back:\n{rendered}"
    );
    assert_eq!(flag_stores(main, parts[1].flag), vec![true]);
}

#[test]
fn a_generic_field_is_expanded_per_instantiation() {
    let source = with_main(
        "    let b: Box[Leaf] = Box { value: leaf(1), marker: leaf(2) }\n    \
         let moved: Leaf = b.value\n    return moved.stamp",
    );
    let (mir_module, rendered) = mir(&source);
    let main = body_named(&mir_module, "main");
    let boxed = local_named(main, "b");
    let parts = main.partial_drops(boxed);
    assert_eq!(
        parts.len(),
        2,
        "`Box[Leaf]` exposes the generic field as a leaf:\n{rendered}"
    );
    assert_eq!(
        parts[0].place.projections,
        vec![ProjectionElem::Field("value".into())]
    );

    // A generic body is lowered once: whether the field's concrete type owns
    // anything is only known per instantiation, so the `value` leaf is tracked
    // and code generation skips its glue where the instantiation owns nothing
    // (see the `generic_instantiation` LLVM IR golden).
    let source = format!(
        "{PRELUDE}\nfn unwrap[T](b: Box[T]) -> T {{\n    \
         let moved: T = b.value\n    return moved\n}}\n\
         fn main() -> Int {{\n    return 0\n}}\n"
    );
    let (mir, rendered) = mir(&source);
    let unwrap = body_named(&mir, "unwrap");
    let boxed = local_named(unwrap, "b");
    assert_eq!(
        unwrap.partial_drops(boxed).len(),
        2,
        "the generic body tracks both leaves; specialisation happens in codegen:\n{rendered}"
    );
}

#[test]
fn a_field_with_its_own_destructor_is_a_leaf_of_the_container() {
    let source = with_main(
        "    let w: Wrapped = Wrapped { own: Whole { handle: 1 }, leaf: leaf(2) }\n    \
         let moved: Whole = w.own\n    return moved.handle",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let wrapped = local_named(main, "w");

    let parts = main.partial_drops(wrapped);
    assert_eq!(parts.len(), 2, "one leaf per field:\n{rendered}");
    assert_eq!(
        parts[0].place.projections,
        vec![ProjectionElem::Field("own".into())]
    );
    assert_eq!(
        parts[1].place.projections,
        vec![ProjectionElem::Field("leaf".into())]
    );
    assert!(
        main.drop_flag(wrapped).is_none(),
        "the container has no destructor of its own, so it is tracked per leaf"
    );
}
