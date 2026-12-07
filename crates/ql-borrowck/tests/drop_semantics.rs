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

#[test]
fn moving_a_droppable_field_out_of_a_plain_owner_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { value: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Holder { inner: Inner }

fn take(value: Inner) -> Int {
    return value.value
}

fn main() -> Int {
    let boxed = Holder { inner: Inner { value: 7 } }
    return take(boxed.inner)
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of field `inner` of `boxed` because type `Holder` owns a value of type `Inner`, which has a destructor"
        )),
        "a plain owner still drops its droppable field, so the field may not leave, got {messages:?}"
    );
}

#[test]
fn returning_a_droppable_field_out_of_a_plain_owner_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { value: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Holder { inner: Inner }

fn pull(boxed: Holder) -> Inner {
    return boxed.inner
}

fn main() -> Int {
    let boxed = Holder { inner: Inner { value: 7 } }
    let pulled = pull(boxed)
    return pulled.value
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of field `inner` of `boxed` because type `Holder` owns a value of type `Inner`, which has a destructor"
        )),
        "returning a droppable field leaves the same hole as passing it, got {messages:?}"
    );
}

#[test]
fn moving_a_droppable_element_out_of_an_array_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { value: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

fn take(value: Inner) -> Int {
    return value.value
}

fn main() -> Int {
    let arr: [Inner; 2] = [Inner { value: 1 }, Inner { value: 2 }]
    return take(arr[0])
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of an element of `arr` because type `[Inner; 2]` owns a value of type `Inner`, which has a destructor"
        )),
        "an array drops every element still in place, got {messages:?}"
    );
}

#[test]
fn moving_a_droppable_field_into_an_aggregate_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { value: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Holder { inner: Inner }

fn main() -> Int {
    let boxed = Holder { inner: Inner { value: 7 } }
    let pair: [Inner; 2] = [boxed.inner, Inner { value: 2 }]
    return pair[1].value
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of field `inner` of `boxed` because type `Holder` owns a value of type `Inner`, which has a destructor"
        )),
        "an aggregate element moves like a call argument, got {messages:?}"
    );
}

#[test]
fn a_field_reached_through_a_pointer_is_not_a_hole() {
    let messages = diagnostic_messages(
        r#"
struct Payload { tag: Int, raw: *mut U8 }

impl Drop for Payload {
    fn drop(move self) -> Void {
        return
    }
}

fn read(value: Payload) -> Int {
    return unsafe { (*value.raw) as Int }
}

fn main() -> Int {
    let payload = Payload { tag: 1, raw: none }
    return read(payload)
}
"#,
    );

    assert!(
        !messages.iter().any(|message| message.contains("cannot move out of")),
        "a path through a raw pointer is not a value any frame owns, got {messages:?}"
    );
}

// 下面三个负例锁住同一条规则：**带析构的类型只能整值移动**，不许把其中一部分
// 搬到新的绑定上。搬走的部分会被登记成“自己拥有一份”，容器的析构器又照旧对整值
// 跑，同一块资源于是释放两次（R1/R2/E3 双 free）；反过来，只搬值不归位还会让源值
// 里那个洞永远不被析构（R9 泄漏）。两种结局都说明“部分搬出”在这套所有权模型里
// 没有正确的落点——要么禁止，要么给部分移动补一套洞跟踪，本题选禁止。

#[test]
fn moving_a_drop_field_out_of_a_move_self_receiver_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { tag: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

struct Owner { inner: Inner }

impl Owner {
    fn unwrap_inner(move self) -> Inner {
        let taken = self.inner
        return taken
    }
}

fn main() -> Int {
    let owner = Owner { inner: Inner { tag: 1 } }
    let inner = owner.unwrap_inner()
    return inner.tag
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of field `inner` of `self` because type `Owner` owns a value of \
             type `Inner`, which has a destructor"
        )),
        "expected the `move self` field move to be rejected, got {messages:?}"
    );
}

#[test]
fn moving_a_drop_payload_out_of_an_enum_value_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Payload { tag: Int }

impl Drop for Payload {
    fn drop(move self) -> Void {
        return
    }
}

enum Slot {
    Full(Payload),
    Empty,
}

fn take_full(slot: Slot) -> Int {
    return match slot {
        Slot.Full(payload) => payload.tag,
        Slot.Empty => 0,
    }
}

fn main() -> Int {
    return take_full(Slot.Full(Payload { tag: 1 }))
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move a payload out of an enum value because the payload is a value of type \
             `Payload`, which has a destructor"
        )),
        "expected the enum payload move to be rejected, got {messages:?}"
    );
}

// `match` 把 scrutinee 复制进临时局部再摘字段：副本不登记析构、来源的 drop
// flag 也不清，绑定再登记析构就会双析构。与枚举 payload 一样按「带析构的值
// 只能整值移动」拒绝。
#[test]
fn moving_a_drop_field_out_of_a_match_scrutinee_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Token { id: Int }

impl Drop for Token {
    fn drop(move self) -> Void {
        return
    }
}

struct Pair { left: Token, right: Token }

fn sum(pair: Pair) -> Int {
    match pair {
        Pair { left, right } => {
            return left.id + right.id
        }
    }
    return 0
}

fn main() -> Int {
    return sum(Pair { left: Token { id: 1 }, right: Token { id: 2 } })
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move a field with a destructor out of a `match` scrutinee because the bound \
             value has type `Token`, which has a destructor"
        )),
        "expected the match field move to be rejected, got {messages:?}"
    );
}

// `let` 解构会真正把所有权搬走，仍然可用；可复制的多字段模式（工单里的
// `Point { x, y }`）不登记析构，也不受上面的新规则影响。
#[test]
fn destructuring_drop_structs_with_let_and_copyable_match_fields_are_allowed() {
    let messages = diagnostic_messages(
        r#"
struct Token { id: Int }

impl Drop for Token {
    fn drop(move self) -> Void {
        return
    }
}

struct Pair { left: Token, right: Token }

struct Point { x: Int, y: Int }

fn destructure_by_let() -> Int {
    let pair = Pair { left: Token { id: 1 }, right: Token { id: 2 } }
    let Pair { left, right } = pair
    return left.id + right.id
}

fn sum_point(point: Point) -> Int {
    match point {
        Point { x, y } => {
            return x + y
        }
    }
    return 0
}

fn main() -> Int {
    return destructure_by_let() + sum_point(Point { x: 2, y: 3 })
}
"#,
    );

    assert!(
        !messages
            .iter()
            .any(|message| message.contains("cannot move a field with a destructor")),
        "let destructuring and copyable match fields must stay usable, got {messages:?}"
    );
}

#[test]
fn moving_a_drop_tuple_slot_out_of_a_value_is_rejected() {
    let messages = diagnostic_messages(
        r#"
struct Inner { tag: Int }

impl Drop for Inner {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let pair = (Inner { tag: 1 }, 0)
    let inner = pair[0]
    return inner.tag
}
"#,
    );

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of tuple slot 0 of `pair` because type `(Inner, Int)` owns a value \
             of type `Inner`, which has a destructor"
        )),
        "expected the tuple slot move to be rejected, got {messages:?}"
    );
}

#[test]
fn whole_value_moves_of_a_drop_type_stay_legal() {
    let source = format!(
        "{FILE}impl File {{
    fn close(move self) -> Int {{
        return self.handle
    }}
}}

fn consume(file: File) -> Int {{
    return file.handle
}}

fn main() -> Int {{
    let file = File {{ handle: 1 }}
    let moved = file
    let first = consume(moved)
    let second = File {{ handle: 2 }}
    let last = second.close()
    return first + last
}}"
    );
    let messages = diagnostic_messages(&source);

    assert!(
        !messages.iter().any(|message| message.contains("cannot move")),
        "整值移动（绑定、传参、`move self` 接收者）不该被拒绝，got {messages:?}"
    );
}

#[test]
fn forwarding_a_move_self_method_from_a_var_self_receiver_is_rejected() {
    let source = format!(
        "{FILE}impl File {{
    fn close(move self) -> Int {{
        return self.handle
    }}
    fn forward(var self) -> Int {{
        return self.close()
    }}
}}

fn main() -> Int {{
    var file = File {{ handle: 1 }}
    return file.forward()
}}"
    );
    let messages = diagnostic_messages(&source);

    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("cannot move out of `self`"))
            .count(),
        1,
        "转发 `move self` 方法会把调用方的值搬走，应该恰好报一次，got {messages:?}"
    );
    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of `self` in a `var self` method because the receiver is an in-place \
             borrow of the caller's value, which the caller still owns and destroys"
        )),
        "expected the forwarded receiver move to be rejected, got {messages:?}"
    );
}

#[test]
fn passing_a_var_self_receiver_by_value_is_rejected() {
    let source = format!(
        "{FILE}impl File {{
    fn forward(var self) -> Int {{
        return consume(self)
    }}
}}

fn consume(file: File) -> Int {{
    return file.handle
}}

fn main() -> Int {{
    var file = File {{ handle: 1 }}
    return file.forward()
}}"
    );
    let messages = diagnostic_messages(&source);

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of `self` in a `var self` method because the receiver is an in-place \
             borrow of the caller's value, which the caller still owns and destroys"
        )),
        "expected the by-value receiver argument to be rejected, got {messages:?}"
    );
}

#[test]
fn returning_a_var_self_receiver_is_rejected() {
    let messages = diagnostic_messages(&format!(
        "{FILE}impl File {{
    fn escape(var self) -> File {{
        return self
    }}
}}

fn main() -> Int {{
    var file = File {{ handle: 1 }}
    let copy = file.escape()
    return copy.handle
}}"
    ));

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of `self` in a `var self` method because the receiver is an in-place \
             borrow of the caller's value, which the caller still owns and destroys"
        )),
        "expected returning the in-place receiver to be rejected, got {messages:?}"
    );
}

#[test]
fn returning_a_shared_receiver_is_rejected() {
    let messages = diagnostic_messages(&format!(
        "{FILE}impl File {{
    fn escape(&self) -> File {{
        return self
    }}
}}

fn main() -> Int {{
    let file = File {{ handle: 1 }}
    let copy = file.escape()
    return copy.handle
}}"
    ));

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of `self` in a `&self` method because the receiver is a borrowed \
             reference of the caller's value, which the caller still owns and destroys"
        )),
        "expected returning the shared receiver to be rejected, got {messages:?}"
    );
}

#[test]
fn forwarding_a_move_self_method_from_an_exclusive_receiver_is_rejected() {
    let messages = diagnostic_messages(&format!(
        "{FILE}impl File {{
    fn close(move self) -> Int {{
        return self.handle
    }}
    fn forward(&mut self) -> Int {{
        return self.close()
    }}
}}

fn main() -> Int {{
    var file = File {{ handle: 1 }}
    return file.forward()
}}"
    ));

    assert!(
        messages.iter().any(|message| message.contains(
            "cannot move out of `self` in a `&mut self` method because the receiver is a mutably \
             borrowed reference of the caller's value, which the caller still owns and destroys"
        )),
        "expected forwarding out of a mutably borrowed receiver to be rejected, got {messages:?}"
    );
}

#[test]
fn whole_value_moves_of_a_borrowed_receiver_stay_legal() {
    let source = format!(
        "{FILE}impl File {{
    fn close(move self) -> Int {{
        return self.handle
    }}
    fn forward_mut(var self) -> Int {{
        return self.peek()
    }}
    fn peek(&self) -> Int {{
        return self.handle
    }}
    fn bump(var self) -> Int {{
        self.handle = self.handle + 1
        return self.handle
    }}
}}

fn consume(file: File) -> Int {{
    return file.handle
}}

fn main() -> Int {{
    var file = File {{ handle: 1 }}
    let seen = file.peek()
    let bumped = file.bump()
    let forwarded = file.forward_mut()
    let moved = file
    let first = consume(moved)
    let second = File {{ handle: 2 }}
    let last = second.close()
    let pair = (1, 2)
    let slot = pair[0]
    let whole = pair
    let total = slot + whole[1]
    return seen + bumped + forwarded + first + last + total
}}"
    );
    let messages = diagnostic_messages(&source);

    assert!(
        !messages
            .iter()
            .any(|message| message.contains("cannot move")),
        "读 Copy 字段、借用接收者转发借用方法、整值移动都不该被拒绝，got {messages:?}"
    );
}
