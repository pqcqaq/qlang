use ql_hir::lower_module as lower_hir;
use ql_mir::{
    CleanupKind, Constant, LocalId, LocalKind, MirBody, MirModule, Operand, Place, ProjectionElem,
    Rvalue, StatementKind, TerminatorKind, lower_module as lower_mir, render_module,
};
use ql_parser::parse_source;
use ql_resolve::resolve_module;

const FILE: &str = r#"
struct File {
    handle: Int,
}

extern "c" {
    fn release(handle: Int) -> Int
    fn notice() -> Void
}

impl Drop for File {
    fn drop(move self) -> Void {
        let _ = release(self.handle)
        return
    }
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

fn rendered(source: &str) -> String {
    mir(source).1
}

fn with_main(body: &str) -> String {
    format!("{FILE}fn main() -> Int {{\n{body}\n}}\n")
}

fn local_named(body: &MirBody, name: &str) -> ql_mir::LocalId {
    body.local_ids()
        .find(|local| body.local(*local).name == name)
        .unwrap_or_else(|| panic!("expected a local named `{name}`"))
}

#[test]
fn a_droppable_binding_gets_a_drop_flag_and_a_destructor_cleanup() {
    let source = with_main("    let file = File { handle: 1 }\n    return 0");
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");

    let file = local_named(main, "file");
    let flag = main
        .drop_flag(file)
        .expect("a droppable binding should have a drop flag");
    assert_eq!(main.local(flag).name, "$drop_flag(file)");

    assert!(
        rendered.contains(&format!(
            "assign l{}($drop_flag(file)) = true",
            flag.index()
        )),
        "the drop flag should start set:\n{rendered}"
    );
    assert!(
        rendered.contains("drops=[c0]"),
        "the scope should register the destructor:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("c0 drop l{} @ s0", file.index())),
        "the cleanup should name the dropped local:\n{rendered}"
    );
}

#[test]
fn a_scope_without_destructors_stays_unchanged() {
    let rendered = rendered(
        r#"
fn main() -> Int {
    let value = 1
    return value
}
"#,
    );

    assert!(!rendered.contains("$drop_flag"), "{rendered}");
    assert!(rendered.contains("drops=[]"), "{rendered}");
    assert!(
        !rendered.contains("run_cleanup"),
        "a program without destructors should run no cleanup:\n{rendered}"
    );
}

#[test]
fn the_destructor_runs_after_every_defer_and_before_storage_dead() {
    let source = with_main("    let file = File { handle: 1 }\n    defer notice()\n    return 0");
    let rendered = rendered(&source);

    let defer_cleanup = cleanup_number(&rendered, "defer notice()");
    let drop_cleanup = cleanup_number(&rendered, "drop l");
    let defer = rendered
        .find(&format!("run_cleanup c{defer_cleanup}"))
        .expect("the defer should run");
    let drop = rendered
        .find(&format!("run_cleanup c{drop_cleanup}"))
        .expect("the destructor should run");
    assert!(
        defer < drop,
        "a `defer` must run before an automatic drop:\n{rendered}"
    );

    let storage_dead = drop
        + rendered[drop..]
            .find("storage_dead")
            .expect("storage_dead should follow the destructor");
    assert!(
        drop < storage_dead,
        "the destructor should run before the local dies:\n{rendered}"
    );
}

/// A `?` leaves through the ordinary scope exit, so the locals it skips over on
/// the way out are still destroyed.
#[test]
fn an_early_return_from_question_destroys_the_locals_it_skips() {
    let source = format!(
        r#"{FILE}
enum Outcome[T, E] {{
    Ok(T),
    Err(E),
}}

fn risky() -> Outcome[Int, Int] {{
    return Outcome.Err(7)
}}

fn forwarded() -> Outcome[Int, Int] {{
    let file = File {{ handle: 1 }}
    defer notice()
    let value = risky()?
    return Outcome.Ok(value)
}}
"#
    );
    let (mir, rendered) = mir(&source);
    let forwarded = body_named(&mir, "forwarded");

    let file = local_named(forwarded, "file");
    let flag = forwarded
        .drop_flag(file)
        .expect("the droppable binding should have a drop flag");

    let error_target = forwarded
        .block_ids()
        .find_map(|block_id| {
            let TerminatorKind::Question { error_target, .. } =
                &forwarded.block(block_id).terminator.kind
            else {
                return None;
            };
            Some(*error_target)
        })
        .expect("`?` should lower to a question terminator");

    // Walk the failure edge: the destructor and the `defer` must run before the
    // body returns, exactly like an explicit `return` would.
    let mut current = error_target;
    let mut ran_drop = false;
    let mut ran_defer = false;
    let mut left = false;
    for _ in 0..32 {
        for statement_id in &forwarded.block(current).statements {
            let StatementKind::RunCleanup { cleanup } = &forwarded.statement(*statement_id).kind
            else {
                continue;
            };
            match forwarded.cleanup(*cleanup).kind {
                CleanupKind::Drop { local } if local == file => ran_drop = true,
                CleanupKind::Defer { .. } => ran_defer = true,
                _ => {}
            }
        }
        match &forwarded.block(current).terminator.kind {
            TerminatorKind::Goto { target } => {
                if *target == forwarded.return_block {
                    left = true;
                    break;
                }
                current = *target;
            }
            TerminatorKind::Branch { then_target, .. } => current = *then_target,
            _ => break,
        }
    }

    assert!(
        ran_defer,
        "the `defer` should run on the `?` failure edge:\n{rendered}"
    );
    assert!(
        ran_drop,
        "the destructor should run on the `?` failure edge:\n{rendered}"
    );
    assert!(
        left,
        "the failure edge should leave through the return block:\n{rendered}"
    );

    // The flag is what keeps the destructor from running twice; it must be
    // present for the skipped local on that edge too.
    assert!(
        rendered.contains(&format!("l{}($drop_flag(file)) = true", flag.index())),
        "the skipped local should keep its drop flag:\n{rendered}"
    );
}

/// The index of the cleanup declared with `kind` in the rendered body.
fn cleanup_number(rendered: &str, kind: &str) -> usize {
    let line = rendered
        .lines()
        .find(|line| line.trim_start().starts_with('c') && line.contains(kind))
        .unwrap_or_else(|| panic!("expected a `{kind}` cleanup:\n{rendered}"));
    line.trim()
        .trim_start_matches('c')
        .split_whitespace()
        .next()
        .and_then(|index| index.parse().ok())
        .unwrap_or_else(|| panic!("expected a cleanup index on `{line}`"))
}

/// The index of the drop cleanup that destroys `local`.
fn cleanup_for_local(rendered: &str, local: LocalId) -> usize {
    let needle = format!("drop l{} @", local.index());
    let line = rendered
        .lines()
        .find(|line| line.trim_start().starts_with('c') && line.contains(&needle))
        .unwrap_or_else(|| panic!("expected a `{needle}` cleanup:\n{rendered}"));
    line.trim()
        .trim_start_matches('c')
        .split_whitespace()
        .next()
        .and_then(|index| index.parse().ok())
        .unwrap_or_else(|| panic!("expected a cleanup index on `{line}`"))
}

/// The rendered text of the body named `name`, so drop counts are not polluted
/// by the destructor bodies that this module also renders.
fn rendered_body(rendered: &str, name: &str) -> String {
    let mut inside = false;
    let mut body = Vec::new();
    for line in rendered.lines() {
        if let Some(rest) = line.strip_prefix("body ") {
            if inside {
                break;
            }
            let mut parts = rest.split_whitespace();
            let _id = parts.next();
            inside = parts.next() == Some(name);
        }
        if inside {
            body.push(line);
        }
    }
    assert!(inside, "expected a `{name}` body:\n{rendered}");
    body.join("\n")
}

#[test]
fn the_destructor_is_guarded_by_the_drop_flag() {
    let source = with_main("    let file = File { handle: 1 }\n    return 0");
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let file = local_named(main, "file");
    let flag = main
        .drop_flag(file)
        .expect("`file` should have a drop flag");

    let mut guarded = false;
    for block_id in main.block_ids() {
        let TerminatorKind::Branch {
            condition,
            then_target,
            ..
        } = &main.block(block_id).terminator.kind
        else {
            continue;
        };
        if *condition != Operand::Place(Place::local(flag)) {
            continue;
        }
        guarded = true;

        let drops = main.block(*then_target).statements.iter().any(|statement| {
            matches!(
                main.statement(*statement).kind,
                StatementKind::RunCleanup { cleanup }
                    if matches!(main.cleanup(cleanup).kind, CleanupKind::Drop { local } if local == file)
            )
        });
        assert!(
            drops,
            "the guarded block should run the destructor:\n{rendered}"
        );
    }
    assert!(guarded, "the drop flag should be branched on:\n{rendered}");
}

#[test]
fn destructors_run_in_reverse_declaration_order() {
    let source = with_main(
        "    let first = File { handle: 1 }\n    let second = File { handle: 2 }\n    return 0",
    );
    let rendered = rendered(&source);

    let second = rendered
        .find("run_cleanup c1")
        .expect("the second destructor should run");
    let first = rendered
        .find("run_cleanup c0")
        .expect("the first destructor should run");
    assert!(
        second < first,
        "the later declaration should be destroyed first:\n{rendered}"
    );
}

#[test]
fn a_reassignment_re_sets_the_drop_flag() {
    let source =
        with_main("    var file = File { handle: 1 }\n    file = File { handle: 2 }\n    return 0");
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let file = local_named(main, "file");
    let main_text = rendered_body(&rendered, "main");

    assert_eq!(
        main_text.matches("($drop_flag(file)) = true").count(),
        2,
        "both the binding and the reassignment should mark the value as owned:\n{rendered}"
    );

    // 旧值在覆盖它的 store 之前析构，新值在作用域出口析构：同一条 cleanup 恰好
    // 跑两次，不多不少。
    let cleanup = cleanup_number(&main_text, "drop");
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{cleanup}"))
            .count(),
        2,
        "the overwritten value and the fresh value should each be destroyed once:\n{rendered}"
    );
    let first_drop = main_text
        .find(&format!("run_cleanup c{cleanup}"))
        .expect("the old value should be destroyed");
    let store = main_text
        .find(&format!("assign l{}(file) =", file.index()))
        .expect("the reassignment should store the fresh value");
    assert!(
        first_drop < store,
        "the old value must be destroyed before the store overwrites it:\n{rendered}"
    );
}

#[test]
fn a_self_reassignment_does_not_drop_the_value_it_moves_back() {
    let source = with_main("    var file = File { handle: 1 }\n    file = file\n    return 0");
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let file = local_named(main, "file");
    let flag = main
        .drop_flag(file)
        .expect("`file` should have a drop flag");
    let main_text = rendered_body(&rendered, "main");

    assert_clear_precedes_its_check(&main_text, file, flag, "file", &rendered);
    assert_eq!(
        main_text.matches("($drop_flag(file)) = true").count(),
        2,
        "the value is owned again after the self move-back:\n{rendered}"
    );
}

#[test]
fn a_reassignment_from_a_moved_local_leaves_only_the_overwritten_value_to_destroy() {
    let source = with_main(
        "    var file = File { handle: 1 }\n    var other = File { handle: 2 }\n    file = other\n    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let main_text = rendered_body(&rendered, "main");
    let other = local_named(main, "other");
    let other_flag = main
        .drop_flag(other)
        .expect("`other` should have a drop flag");
    assert_clear_precedes_its_check(&main_text, other, other_flag, "other", &rendered);

    let file_cleanup = cleanup_for_local(&main_text, local_named(main, "file"));
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{file_cleanup}"))
            .count(),
        2,
        "the overwritten value and the moved-in value are each destroyed once:\n{rendered}"
    );
}

#[test]
fn a_reassignment_that_moves_the_old_value_into_a_call_drops_only_the_new_one() {
    let source = format!(
        "{FILE}fn pass(value: File) -> File {{\n    return value\n}}\n\nfn main() -> Int {{\n    var file = File {{ handle: 1 }}\n    file = pass(file)\n    return 0\n}}\n"
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let file = local_named(main, "file");
    let flag = main
        .drop_flag(file)
        .expect("`file` should have a drop flag");
    let main_text = rendered_body(&rendered, "main");

    assert_clear_precedes_its_check(&main_text, file, flag, "file", &rendered);
}

#[test]
fn a_reassignment_inside_a_loop_drops_the_previous_iteration_value() {
    let source = with_main(
        "    var file = File { handle: 1 }\n    var i = 0\n    while i < 3 {\n        file = File { handle: i }\n        i = i + 1\n    }\n    return 0",
    );
    let rendered = rendered(&source);
    let main_text = rendered_body(&rendered, "main");
    let cleanup = cleanup_number(&main_text, "drop");

    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{cleanup}"))
            .count(),
        2,
        "each iteration overwrites the previous value, and the scope exit destroys the last one:\n{rendered}"
    );
}

#[test]
fn a_reassignment_of_an_aggregate_drops_the_fields_it_held() {
    let source = r#"
struct Inner { tag: Int }
struct Outer { inner: Inner }

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    var outer = Outer { inner: Inner { tag: 1 } }
    outer = Outer { inner: Inner { tag: 2 } }
    return 0
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");
    let main_text = rendered_body(&rendered, "main");
    let outer = local_named(main, "outer");
    assert!(
        main.drop_type(outer).is_some(),
        "the aggregate owns a droppable field, so it is destroyed as a whole:\n{rendered}"
    );

    let cleanup = cleanup_for_local(&main_text, outer);
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{cleanup}"))
            .count(),
        2,
        "the overwritten aggregate and the fresh aggregate both run their field drops:\n{rendered}"
    );
}

/// 断言：`local` 的 drop flag 在生成的 drop 检查之前已被清掉，因此那次检查在
/// 运行期是空操作（值已经移出，不能再析构一次）。
fn assert_clear_precedes_its_check(
    rendered_body: &str,
    local: LocalId,
    flag: LocalId,
    name: &str,
    rendered: &str,
) {
    let flag_place = format!("l{}($drop_flag({name}))", flag.index());
    let cleared = format!("assign {flag_place} = false");
    let clear = rendered_body
        .find(&cleared)
        .unwrap_or_else(|| panic!("`{}` should be cleared here:\n{rendered}", name));
    let checked = format!("branch {flag_place} ?");
    let check = rendered_body[clear..]
        .find(&checked)
        .map(|offset| clear + offset)
        .unwrap_or_else(|| {
            panic!(
                "`{}` should be checked before it is dropped:\n{rendered}",
                name
            )
        });
    assert!(
        !rendered_body[clear..check].contains(&format!("assign {flag_place} = true")),
        "`{}` must not be re-owned between the move and its drop check:\n{rendered}",
        name
    );
    assert!(
        rendered_body.contains(&format!("drop l{} @", local.index())),
        "the local still needs a destruction site:\n{rendered}"
    );
}

#[test]
fn a_value_parameter_owns_its_destructor() {
    let source = r#"
struct Guard { tag: Int }

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn take(guard: Guard) -> Int {
    return 0
}

fn main() -> Int {
    let guard = Guard { tag: 1 }
    return take(guard)
}
"#;

    let (mir, rendered) = mir(source);
    let take = body_named(&mir, "take");
    let guard = local_named(take, "guard");
    assert!(
        take.drop_flag(guard).is_some(),
        "a by-value parameter should carry a drop flag:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("drop l{}", guard.index())),
        "a by-value parameter should be dropped:\n{rendered}"
    );

    let destructor = body_named(&mir, "drop");
    let receiver = local_named(destructor, "self");
    assert!(
        destructor.drop_flag(receiver).is_none(),
        "a destructor must not drop its own `self`:\n{rendered}"
    );
}

#[test]
fn a_value_moved_into_a_struct_field_clears_its_own_drop_flag() {
    let source = r#"
struct Inner { tag: Int }
struct Outer { inner: Inner }

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

impl Drop for Outer {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let inner = Inner { tag: 1 }
    let outer = Outer { inner: inner }
    return 0
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");
    let inner = local_named(main, "inner");
    let flag = main
        .drop_flag(inner)
        .expect("`inner` should have a drop flag");

    assert!(
        rendered.contains(&format!(
            "assign l{}($drop_flag(inner)) = false",
            flag.index()
        )),
        "the struct owns the value now, so the local must stop owning it:\n{rendered}"
    );

    let outer = local_named(main, "outer");
    assert!(
        main.drop_flag(outer).is_some(),
        "`Outer` owns a droppable field, so it is destroyed itself:\n{rendered}"
    );
}

#[test]
fn a_struct_that_only_owns_a_droppable_field_is_destroyed_itself() {
    let source = r#"
struct Inner { tag: Int }
struct Outer { inner: Inner }

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let inner = Inner { tag: 1 }
    let outer = Outer { inner: inner }
    return 0
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");
    let outer = local_named(main, "outer");

    assert!(
        main.drop_flag(outer).is_some(),
        "`Outer` has no `Drop` of its own but still owns its field:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("drop l{}", outer.index())),
        "the outer value should be destroyed, if only field by field:\n{rendered}"
    );
}

#[test]
fn moving_a_value_into_a_tuple_or_array_clears_its_drop_flag() {
    let source = r#"
struct Guard { tag: Int }

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let first = Guard { tag: 1 }
    let pair: (Guard, Int) = (first, 2)
    let second = Guard { tag: 3 }
    let many: [Guard; 2] = [second, Guard { tag: 4 }]
    return pair[1]
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");

    for name in ["first", "second"] {
        let local = local_named(main, name);
        let flag = main
            .drop_flag(local)
            .expect("a droppable binding should have a drop flag");
        assert!(
            rendered.contains(&format!(
                "assign l{}($drop_flag({name})) = false",
                flag.index()
            )),
            "`{name}` moved into an aggregate that is destroyed, so it must stop owning it:\n{rendered}"
        );
    }
}

#[test]
fn a_value_inside_an_enum_variant_moves_ownership_to_the_local() {
    let source = r#"
struct Guard { tag: Int }
enum Slot { Empty, Full { value: Guard } }

impl Drop for Guard {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let guard = Guard { tag: 1 }
    let slot: Slot = Slot.Full { value: guard }
    return 0
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");
    let guard = local_named(main, "guard");
    let flag = main
        .drop_flag(guard)
        .expect("`guard` should have a drop flag");

    assert!(
        rendered.contains(&format!(
            "assign l{}($drop_flag(guard)) = false",
            flag.index()
        )),
        "constructing an owning enum moves the payload out of its local:\n{rendered}"
    );
    let slot = local_named(main, "slot");
    assert!(
        main.drop_flag(slot).is_some(),
        "an owning enum is destroyed at scope exit:\n{rendered}"
    );
}

#[test]
fn a_block_whose_tail_is_an_assignment_still_runs_its_scope_exit() {
    let source = with_main(
        "    var out: Int = 0\n    {\n        let file = File { handle: 1 }\n        out = 5\n    }\n    return out",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let file = local_named(main, "file");

    assert!(
        rendered.contains(&format!("drop l{}", file.index())),
        "the block should register the destructor:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!(
            "assign l{}($drop_flag(file)) = true",
            main.drop_flag(file)
                .expect("`file` should have a drop flag")
                .index()
        )),
        "the binding should own the value:\n{rendered}"
    );

    let mut guarded = false;
    for block_id in main.block_ids() {
        let TerminatorKind::Branch {
            condition,
            then_target,
            ..
        } = &main.block(block_id).terminator.kind
        else {
            continue;
        };
        let Operand::Place(place) = condition else {
            continue;
        };
        if place.base
            != main
                .drop_flag(file)
                .expect("`file` should have a drop flag")
        {
            continue;
        }
        guarded = true;
        let drops = main.block(*then_target).statements.iter().any(|statement| {
            matches!(
                main.statement(*statement).kind,
                StatementKind::RunCleanup { cleanup }
                    if matches!(main.cleanup(cleanup).kind, CleanupKind::Drop { local } if local == file)
            )
        });
        assert!(
            drops,
            "the guarded block should run the destructor:\n{rendered}"
        );
    }
    assert!(
        guarded,
        "a block whose tail is an assignment must still branch on the drop flag:\n{rendered}"
    );
}
#[test]
fn a_value_moved_into_a_returned_aggregate_is_not_destroyed_by_the_callee() {
    let source = format!(
        r#"{FILE}
struct Inner {{
    handle: Int,
}}

impl Drop for Inner {{
    fn drop(move self) -> Void {{
        let _ = release(self.handle)
        return
    }}
}}

struct Outer {{
    inner: Inner,
    tag: Int,
}}

fn make() -> Outer {{
    let inner = Inner {{ handle: 3 }}
    return Outer {{ inner: inner, tag: 4 }}
}}

fn main() -> Int {{
    let outer = make()
    return outer.tag
}}
"#
    );
    let (mir, rendered) = mir(&source);
    let make = body_named(&mir, "make");
    let inner = local_named(make, "inner");
    let flag = make
        .drop_flag(inner)
        .expect("`inner` should have a drop flag");
    let cleared = make.block_ids().any(|block_id| {
        make.block(block_id).statements.iter().any(|statement| {
            matches!(
                make.statement(*statement).kind,
                StatementKind::Assign { ref place, ref value }
                    if place.base == flag
                        && matches!(value, Rvalue::Use(Operand::Constant(Constant::Bool(false))))
            )
        })
    });
    assert!(
        cleared,
        "moving `inner` into the returned struct must clear its flag:\n{rendered}"
    );
}

#[test]
fn an_array_of_droppable_elements_is_owned_by_the_array_local() {
    let source = r#"
struct Item { tag: Int }

impl Drop for Item {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}

fn main() -> Int {
    let items: [Item; 3] = [Item { tag: 1 }, Item { tag: 2 }, Item { tag: 3 }]
    return 0
}
"#;
    let (mir, rendered) = mir(source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");
    let flag = main
        .drop_flag(items)
        .expect("`items` should have a drop flag");
    let cleanup = cleanup_number(&rendered, "drop");

    assert!(
        main.drop_type(items).is_some(),
        "the array local's drop cleanup needs the array type to know its elements:\n{rendered}"
    );
    assert!(
        main.drop_target(items).is_none(),
        "an array itself declares no destructor; its elements are destroyed one by one:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!(
            "assign l{}($drop_flag(items)) = true",
            flag.index()
        )),
        "`items` owns the array, so it has a drop flag:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("c{cleanup} drop l{} @ s0", items.index())),
        "the array itself is destroyed as one cleanup:\n{rendered}"
    );
    let element_drops = main
        .drop_flags()
        .filter(|(local, _)| *local != items)
        .count();
    assert_eq!(
        element_drops, 0,
        "element temporaries must not carry their own drop flags:\n{rendered}"
    );
}

#[test]
fn a_for_loop_over_an_owning_array_consumes_its_elements() {
    let source = with_main(
        "    let items: [File; 2] = [File { handle: 1 }, File { handle: 2 }]\n    for item in items {\n        let _ = item.handle\n    }\n    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");
    let flag = main
        .drop_flag(items)
        .expect("`items` should have a drop flag");
    let loop_block = main
        .block_ids()
        .find(|block_id| {
            matches!(
                &main.block(*block_id).terminator.kind,
                TerminatorKind::ForLoop {
                    iterable: Operand::Place(place),
                    ..
                } if place.base == items
            )
        })
        .expect("expected a for loop over `items`");
    let TerminatorKind::ForLoop {
        preheader,
        body_target,
        exit_target,
        ..
    } = &main.block(loop_block).terminator.kind
    else {
        unreachable!("the loop block carries a `for` terminator");
    };
    assert_ne!(
        *preheader, *body_target,
        "the preheader is outside the loop:\n{rendered}"
    );
    assert_ne!(
        *preheader, *exit_target,
        "the preheader is not the loop exit"
    );

    // The flag clear is what hands ownership to the loop: it must happen on the
    // entry edge, before the header checks whether there is anything to iterate.
    assert!(
        main.block(*preheader)
            .statements
            .iter()
            .any(|statement_id| {
                matches!(
                    &main.statement(*statement_id).kind,
                    StatementKind::Assign {
                        place,
                        value: Rvalue::Use(Operand::Constant(Constant::Bool(false))),
                    } if place.base == flag
                )
            }),
        "the loop entry should clear the iterable's drop flag:\n{rendered}"
    );

    // The elements the loop never reached are destroyed on early exits only, so
    // they live in the loop scope's remainder list, not in its ordinary drops.
    let remainder = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.remainder_drops.iter().copied())
        .find(|cleanup_id| {
            matches!(
                &main.cleanup(*cleanup_id).kind,
                CleanupKind::DropRemaining { place, .. } if place.base == items
            )
        })
        .unwrap_or_else(|| panic!("expected a remainder cleanup for `items`:\n{rendered}"));
    assert!(
        matches!(
            &main.cleanup(remainder).kind,
            CleanupKind::DropRemaining { index_block, .. } if *index_block == loop_block
        ),
        "the remainder cleanup must resume from the loop header:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("drop_remaining l{}[0]", items.index())),
        "the loop should drop the elements it did not consume:\n{rendered}"
    );
}

#[test]
fn a_for_loop_over_a_copy_array_keeps_the_iterable_untouched() {
    let source = with_main(
        "    let items: [Int; 2] = [1, 2]\n    for item in items {\n        let _ = item\n    }\n    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");

    assert!(
        main.drop_flag(items).is_none(),
        "a copy array owns nothing, so it needs no drop flag:\n{rendered}"
    );
    assert!(
        main.scopes()
            .iter()
            .all(|scope| scope.remainder_drops.is_empty()),
        "a copy array is not consumed by the loop:\n{rendered}"
    );
    assert!(
        !rendered.contains("drop_remaining"),
        "a copy iterable needs no remainder cleanup:\n{rendered}"
    );
}

#[test]
fn a_for_loop_that_binds_nothing_does_not_consume_the_iterable() {
    let source = with_main(
        "    let items: [File; 2] = [File { handle: 1 }, File { handle: 2 }]\n    for _ in items {\n    }\n    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");
    let flag = main
        .drop_flag(items)
        .expect("`items` should have a drop flag");

    // With no binding there is nothing to move out of the iterable, so the loop
    // stays a plain read and the whole array is destroyed in one cleanup.
    assert!(
        !main
            .scopes()
            .iter()
            .any(|scope| !scope.remainder_drops.is_empty()),
        "the iterable is not consumed:\n{rendered}"
    );
    assert!(
        !rendered.contains("drop_remaining"),
        "no element is moved out, so nothing is left to drop:\n{rendered}"
    );
    assert!(
        !rendered.contains(&format!("l{}($drop_flag(items)) = false", flag.index())),
        "the unbound loop keeps the iterable's flag:\n{rendered}"
    );
}

#[test]
fn a_for_loop_over_an_owning_tuple_consumes_elements_through_tuple_projection() {
    let source = with_main(
        "    let pair: (File, File) = (File { handle: 1 }, File { handle: 2 })\n    for item in pair {\n        let _ = item.handle\n    }\n    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let pair = local_named(main, "pair");

    let remainder = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.remainder_drops.iter().copied())
        .find(|cleanup_id| {
            matches!(
                &main.cleanup(*cleanup_id).kind,
                CleanupKind::DropRemaining { place, .. } if place.base == pair
            )
        })
        .unwrap_or_else(|| panic!("expected a remainder cleanup for `pair`:\n{rendered}"));
    assert!(
        matches!(
            &main.cleanup(remainder).kind,
            CleanupKind::DropRemaining { index_block, .. } if main.scopes().iter().any(|scope| scope.remainder_drops.contains(&remainder))
        ),
        "the remainder cleanup belongs to the loop scope:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("drop_remaining l{}[0]", pair.index())),
        "the tuple loop drops the elements it did not consume:\n{rendered}"
    );
}

/// The projected iterable of a consuming loop is first moved into a fresh
/// temporary local in the loop preheader; the loop then consumes that local
/// exactly like any other whole-local iterable. Returns `(header, temp,
/// source_place)` when such a materialization is present.
fn projected_iterable(
    body: &MirBody,
) -> Option<(ql_mir::BasicBlockId, LocalId, Place)> {
    for block_id in body.block_ids() {
        let TerminatorKind::ForLoop {
            iterable: Operand::Place(iterable),
            preheader,
            ..
        } = &body.block(block_id).terminator.kind
        else {
            continue;
        };
        if !iterable.projections.is_empty() {
            continue;
        }
        let temp = iterable.base;
        for statement_id in &body.block(*preheader).statements {
            let StatementKind::Assign { place, value } = &body.statement(*statement_id).kind else {
                continue;
            };
            let Rvalue::Use(Operand::Place(source)) = value else {
                continue;
            };
            if place.base == temp
                && place.projections.is_empty()
                && source.base != temp
                && !source.projections.is_empty()
            {
                return Some((block_id, temp, source.clone()));
            }
        }
    }
    None
}

#[test]
fn a_for_loop_over_a_projected_field_consumes_the_field_through_a_temporary() {
    let source = format!(
        "{FILE}
struct Holder {{
    items: [File; 2],
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ items: [File {{ handle: 1 }}, File {{ handle: 2 }}] }}
    for item in holder.items {{
        let _ = item.handle
    }}
    return 0
}}
"
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let holder = local_named(main, "holder");
    let (header, temp, source) = projected_iterable(main).unwrap_or_else(|| {
        panic!("expected the projected iterable to be materialized:\n{rendered}")
    });

    assert!(
        matches!(
            source.projections.as_slice(),
            [ProjectionElem::Field(name)] if name == "items"
        ),
        "the preheader moves `holder.items` into the loop temporary:\n{rendered}"
    );
    assert_eq!(source.base, holder);
    assert!(
        matches!(main.local(temp).kind, LocalKind::Temp),
        "the loop iterable is a temporary local:\n{rendered}"
    );

    // The container no longer destroys the field as a whole: it switches to one
    // flag per owning leaf, and the move already cleared the two it gave away.
    assert!(
        main.drop_flag(holder).is_none(),
        "the whole-value flag is replaced by per-leaf flags:\n{rendered}"
    );
    let leaves = main.partial_drops(holder);
    assert_eq!(leaves.len(), 2, "each element is an owning leaf:\n{rendered}");
    assert!(
        leaves.iter().all(|leaf| leaf.path.first()
            == Some(&ql_typeck::StaticPath::Field("items".to_owned()))),
        "the leaves live under `items`:\n{rendered}"
    );

    // The loop's remainder cleanup names the temporary, not the container.
    let remainder = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.remainder_drops.iter().copied())
        .find(|cleanup_id| {
            matches!(
                &main.cleanup(*cleanup_id).kind,
                CleanupKind::DropRemaining { place, .. } if place.base == temp && place.projections.is_empty()
            )
        })
        .unwrap_or_else(|| panic!("expected a remainder cleanup for the loop temporary:\n{rendered}"));
    assert!(
        matches!(
            &main.cleanup(remainder).kind,
            CleanupKind::DropRemaining { index_block, .. } if *index_block == header
        ),
        "the remainder cleanup resumes from the loop header:\n{rendered}"
    );
    assert!(
        rendered.contains(&format!("drop_remaining l{}", temp.index())),
        "the loop drops the elements it did not consume:\n{rendered}"
    );
}
#[test]
fn a_for_loop_over_a_nested_projected_field_consumes_it_through_a_temporary() {
    let source = format!(
        "{FILE}
struct Inner {{
    items: [File; 2],
}}

struct Outer {{
    inner: Inner,
}}

fn main() -> Int {{
    let outer: Outer = Outer {{ inner: Inner {{ items: [File {{ handle: 1 }}, File {{ handle: 2 }}] }} }}
    for item in outer.inner.items {{
        let _ = item.handle
    }}
    return 0
}}
"
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let outer = local_named(main, "outer");
    let (_header, temp, source) = projected_iterable(main).unwrap_or_else(|| {
        panic!("expected the nested projected iterable to be materialized:\n{rendered}")
    });

    assert_eq!(source.base, outer);
    assert!(
        matches!(
            source.projections.as_slice(),
            [ProjectionElem::Field(inner), ProjectionElem::Field(items)]
                if inner == "inner" && items == "items"
        ),
        "the preheader moves `outer.inner.items` into the loop temporary:\n{rendered}"
    );
    assert!(matches!(main.local(temp).kind, LocalKind::Temp));
    assert!(
        main.drop_flag(outer).is_none(),
        "the nested container switches to per-leaf flags:\n{rendered}"
    );
    assert_eq!(main.partial_drops(outer).len(), 2);
    assert!(
        rendered.contains(&format!("drop_remaining l{}", temp.index())),
        "the loop drops the elements it did not consume:\n{rendered}"
    );
}

#[test]
fn a_for_loop_over_a_projected_tuple_slot_consumes_it_through_a_temporary() {
    let source = format!(
        "{FILE}
struct Holder {{
    pair: (File, File),
}}

fn main() -> Int {{
    let holder: Holder = Holder {{ pair: (File {{ handle: 1 }}, File {{ handle: 2 }}) }}
    for item in holder.pair {{
        let _ = item.handle
    }}
    return 0
}}
"
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let holder = local_named(main, "holder");
    let (header, temp, source) = projected_iterable(main).unwrap_or_else(|| {
        panic!("expected the tuple-slot iterable to be materialized:\n{rendered}")
    });

    assert_eq!(source.base, holder);
    assert!(
        matches!(
            source.projections.as_slice(),
            [ProjectionElem::Field(name)] if name == "pair"
        ),
        "the preheader moves `holder.pair` into the loop temporary:\n{rendered}"
    );
    assert!(matches!(main.local(temp).kind, LocalKind::Temp));
    assert!(main.drop_flag(holder).is_none());
    assert_eq!(main.partial_drops(holder).len(), 2);
    let remainder = main
        .scopes()
        .iter()
        .flat_map(|scope| scope.remainder_drops.iter().copied())
        .find(|cleanup_id| {
            matches!(
                &main.cleanup(*cleanup_id).kind,
                CleanupKind::DropRemaining { place, .. } if place.base == temp && place.projections.is_empty()
            )
        })
        .unwrap_or_else(|| panic!("expected a remainder cleanup for the loop temporary:\n{rendered}"));
    assert!(
        matches!(
            &main.cleanup(remainder).kind,
            CleanupKind::DropRemaining { index_block, .. } if *index_block == header
        ),
        "the remainder cleanup resumes from the loop header:\n{rendered}"
    );
}

/// The `drop_place` cleanup that destroys a projected place of `local`.
fn cleanup_drop_place(rendered: &str, local: LocalId) -> usize {
    let needle = format!("drop_place l{}[", local.index());
    let line = rendered
        .lines()
        .find(|line| line.trim_start().starts_with('c') && line.contains(&needle))
        .unwrap_or_else(|| panic!("expected a `{needle}` cleanup: {rendered}"));
    line.trim()
        .trim_start_matches('c')
        .split_whitespace()
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("unexpected cleanup line `{line}`: {rendered}"))
}

/// Count the `RunCleanup` statements of `body` whose cleanup matches.
fn run_cleanup_count(body: &MirBody, mut predicate: impl FnMut(&CleanupKind) -> bool) -> usize {
    let mut count = 0;
    for block_id in body.block_ids() {
        for statement in &body.block(block_id).statements {
            if let StatementKind::RunCleanup { cleanup } = &body.statement(*statement).kind
                && predicate(&body.cleanup(*cleanup).kind)
            {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn a_field_reassignment_drops_the_old_field_before_the_store() {
    let source = format!(
        "{FILE}
struct Holder {{
    leaf: File,
    tag: Int,
}}

fn main() -> Int {{
    var holder: Holder = Holder {{ leaf: File {{ handle: 1 }}, tag: 0 }}
    holder.leaf = File {{ handle: 2 }}
    return 0
}}
"
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let holder = local_named(main, "holder");
    let main_text = rendered_body(&rendered, "main");

    let old_value = cleanup_drop_place(&main_text, holder);
    let store = main_text
        .find(&format!("assign l{}(holder).leaf", holder.index()))
        .unwrap_or_else(|| panic!("expected the field store: {main_text}"));
    let drop = main_text
        .find(&format!("run_cleanup c{old_value}"))
        .unwrap_or_else(|| panic!("expected the old field to be destroyed: {main_text}"));
    assert!(
        drop < store,
        "the old field must be destroyed before the store: {main_text}"
    );
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{old_value}"))
            .count(),
        1,
        "the overwritten field is destroyed exactly once: {main_text}"
    );
    let whole = cleanup_for_local(&main_text, holder);
    assert_eq!(
        main_text.matches(&format!("run_cleanup c{whole}")).count(),
        1,
        "the holder is destroyed once at scope exit: {main_text}"
    );
}

#[test]
fn a_tuple_element_reassignment_drops_the_old_element_before_the_store() {
    let source = with_main(
        "    var pair: (File, File) = (File { handle: 1 }, File { handle: 2 })
    pair[0] = File { handle: 3 }
    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let pair = local_named(main, "pair");
    let main_text = rendered_body(&rendered, "main");

    let old_value = cleanup_drop_place(&main_text, pair);
    let store = main_text
        .find(&format!("assign l{}(pair)[", pair.index()))
        .unwrap_or_else(|| panic!("expected the tuple-element store: {main_text}"));
    let drop = main_text
        .find(&format!("run_cleanup c{old_value}"))
        .unwrap_or_else(|| panic!("expected the old element to be destroyed: {main_text}"));
    assert!(
        drop < store,
        "the old element must be destroyed before the store: {main_text}"
    );
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{old_value}"))
            .count(),
        1,
        "the overwritten element is destroyed exactly once: {main_text}"
    );
    let whole = cleanup_for_local(&main_text, pair);
    assert_eq!(
        main_text.matches(&format!("run_cleanup c{whole}")).count(),
        1,
        "the tuple is destroyed once at scope exit: {main_text}"
    );
}

#[test]
fn an_array_element_reassignment_drops_the_old_element_before_the_store() {
    let source = with_main(
        "    var items: [File; 2] = [File { handle: 1 }, File { handle: 2 }]
    items[0] = File { handle: 3 }
    return 0",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");
    let main_text = rendered_body(&rendered, "main");

    let old_value = cleanup_drop_place(&main_text, items);
    let store = main_text
        .find(&format!("assign l{}(items)[", items.index()))
        .unwrap_or_else(|| panic!("expected the element store: {main_text}"));
    let drop = main_text
        .find(&format!("run_cleanup c{old_value}"))
        .unwrap_or_else(|| panic!("expected the old element to be destroyed: {main_text}"));
    assert!(
        drop < store,
        "the old element must be destroyed before the store: {main_text}"
    );
    assert_eq!(
        main_text
            .matches(&format!("run_cleanup c{old_value}"))
            .count(),
        1,
        "the overwritten element is destroyed exactly once: {main_text}"
    );
    let whole = cleanup_for_local(&main_text, items);
    assert_eq!(
        main_text.matches(&format!("run_cleanup c{whole}")).count(),
        1,
        "the array is destroyed once at scope exit: {main_text}"
    );
}

#[test]
fn a_dynamic_index_reassignment_does_not_destroy_a_moved_leaf_again() {
    let source = with_main(
        "    var items: [File; 2] = [File { handle: 1 }, File { handle: 2 }]
    let moved: File = items[0]
    var index: Int = 1
    items[index] = File { handle: 3 }
    return moved.handle + index",
    );
    let (mir, rendered) = mir(&source);
    let main = body_named(&mir, "main");
    let items = local_named(main, "items");
    let main_text = rendered_body(&rendered, "main");

    assert!(
        main.drop_flag(items).is_none() && !main.partial_drops(items).is_empty(),
        "the moved-from array must be tracked per leaf: {main_text}"
    );
    assert!(
        main_text.contains("drop_part"),
        "the live array leaves keep their own destructor: {main_text}"
    );
    assert_eq!(
        run_cleanup_count(main, |kind| matches!(
            kind,
            CleanupKind::DropPlace { place, .. } if place.base == items
        )),
        0,
        "a run-time index cannot name the hole an earlier move left, so the overwrite must not destroy the indexed place unconditionally: {main_text}"
    );
}
