//! G18: 借用接收者的「部分搬出」。
//!
//! `&self` / `&mut self` / `var self` 借的是调用方的 place：调用点没有交出任何
//! 部分的所有权，作用域出口仍按整值析构自己那个值。所以从 `self` 身上搬走一个
//! 带析构的部分和整值搬出（G15）一样不成立——区别只是搬走的是整值还是其中一块。
//! 这条规则与 M6b2 的析构洞规则（`reject_field_move_out_of_a_drop_type`）在
//! 同一处代码里收口：借用接收者先按「借来的值不能拆搬」报，措辞与 G15 同族；
//! `move self` 接收者仍按原有析构洞/`Drop` 措辞保守拒绝，不在这条规则里。

use ql_borrowck::{analyze_module as analyze_borrowck, render_result};
use ql_diagnostics::Diagnostic;
use ql_hir::lower_module as lower_hir;
use ql_mir::lower_module as lower_mir;
use ql_parser::parse_source;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

fn diagnostic_messages(source: &str) -> Vec<String> {
    borrowck_diagnostics(source)
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

fn borrowck_diagnostics(source: &str) -> Vec<Diagnostic> {
    let ast = parse_source(source).expect("source should parse");
    let hir = lower_hir(&ast);
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir(&hir, &resolution);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    let _ = render_result(&borrowck, &mir);

    borrowck.diagnostics().to_vec()
}

const OWNING_LEAF: &str = r#"
struct Inner {
    tag: Int,
}

impl Drop for Inner {
    fn drop(move self) -> Void {
        let touched = self.tag + 1
        return
    }
}
"#;

#[test]
fn rejects_a_drop_field_move_out_of_a_var_self_receiver() {
    let source = format!(
        "{OWNING_LEAF}
struct Owner {{
    inner: Inner,
}}

impl Owner {{
    fn unwrap(var self) -> Int {{
        let taken: Inner = self.inner
        return taken.tag
    }}
}}

fn main() -> Int {{
    var owner: Owner = Owner {{ inner: Inner {{ tag: 1 }} }}
    return owner.unwrap()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `inner` of `self` in a `var self` method because the receiver is an in-place borrow of the caller's value, which the caller still owns and destroys"),
        "expected the borrow-family rejection for a `var self` partial move, got {messages:?}"
    );
}

#[test]
fn rejects_a_drop_field_move_out_of_an_exclusive_receiver() {
    let source = format!(
        "{OWNING_LEAF}
struct Owner {{
    inner: Inner,
}}

impl Owner {{
    fn unwrap(&mut self) -> Int {{
        let taken: Inner = self.inner
        return taken.tag
    }}
}}

fn main() -> Int {{
    var owner: Owner = Owner {{ inner: Inner {{ tag: 1 }} }}
    return owner.unwrap()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `inner` of `self` in a `&mut self` method because the receiver is a mutably borrowed reference of the caller's value, which the caller still owns and destroys"),
        "expected the borrow-family rejection for an `&mut self` partial move, got {messages:?}"
    );
}

#[test]
fn rejects_a_drop_field_move_out_of_a_shared_receiver() {
    let source = format!(
        "{OWNING_LEAF}
struct Owner {{
    inner: Inner,
}}

impl Owner {{
    fn unwrap(&self) -> Int {{
        let taken: Inner = self.inner
        return taken.tag
    }}
}}

fn main() -> Int {{
    let owner: Owner = Owner {{ inner: Inner {{ tag: 1 }} }}
    return owner.unwrap()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            == "cannot move out of field `inner` of `self` in a `&self` method because the receiver is a borrowed reference of the caller's value, which the caller still owns and destroys"),
        "expected the borrow-family rejection for an `&self` partial move, got {messages:?}"
    );
}

#[test]
fn move_self_keeps_the_drop_hole_wording() {
    let source = format!(
        "{OWNING_LEAF}
struct Owner {{
    inner: Inner,
}}

impl Owner {{
    fn unwrap(move self) -> Int {{
        let taken: Inner = self.inner
        return taken.tag
    }}
}}

fn main() -> Int {{
    let owner: Owner = Owner {{ inner: Inner {{ tag: 1 }} }}
    return owner.unwrap()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.iter().any(|message| message
            .contains("cannot move out of field `inner` of `self` because type `Owner` owns a value of type `Inner`, which has a destructor")),
        "`move self` keeps the conservative drop-hole rejection, got {messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("method because the receiver is")),
        "`move self` is not a borrowed receiver and must not get the borrow-family wording, got {messages:?}"
    );
}

#[test]
fn moving_a_copyable_field_out_of_a_borrowed_receiver_stays_allowed() {
    let source = r#"
struct Plain {
    count: Int,
    stamp: Int,
}

impl Plain {
    fn read(&self) -> Int {
        let copied = self.count
        return copied + self.stamp
    }
    fn bump(var self) -> Int {
        let copied: Int = self.count
        self.count = copied + 1
        return self.count
    }
}

fn main() -> Int {
    var plain: Plain = Plain { count: 1, stamp: 2 }
    return plain.read() + plain.bump()
}
"#;

    let messages = diagnostic_messages(source);
    assert!(
        messages.is_empty(),
        "copying scalars out of a borrowed receiver stays accepted, got {messages:?}"
    );
}

#[test]
fn writing_through_a_var_self_receiver_stays_allowed() {
    let source = format!(
        "{OWNING_LEAF}
struct Counter {{
    inner: Inner,
    count: Int,
}}

impl Counter {{
    fn reset(var self) -> Int {{
        self.count = 0
        return self.count + self.inner.tag
    }}
}}

fn main() -> Int {{
    var counter: Counter = Counter {{ inner: Inner {{ tag: 3 }}, count: 9 }}
    return counter.reset()
}}
"
    );

    let messages = diagnostic_messages(&source);
    assert!(
        messages.is_empty(),
        "in-place writes through `var self` stay accepted, got {messages:?}"
    );
}
