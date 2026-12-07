mod support;

use ql_typeck::{
    ImportedMethod, ImportedMethodOrigin, ImportedMethodTable, ImportedType, ReceiverKind,
};
use support::diagnostics;
use support::imported_method_diagnostic_messages;

/// 五个算术操作符（`+ - * / %`）都通过 `op_*` 前缀方法声明。
///
/// 这一段把「协议名 → 符号」的整张表跑一遍：每个 `extend` 块里只放一个方法，
/// 五条表达式全部通过、没有诊断。协议不是按类型注册的开关，而是同包方法名
/// 本身——只要方法在，`a OP b` 就能编译。
#[test]
fn arithmetic_operators_lower_to_protocol_methods() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(self, other: Pair) -> Pair {
        return Pair { x: self.x + other.x, y: self.y + other.y }
    }

    pub fn op_sub(self, other: Pair) -> Pair {
        return Pair { x: self.x - other.x, y: self.y - other.y }
    }

    pub fn op_mul(self, other: Pair) -> Pair {
        return Pair { x: self.x * other.x, y: self.y * other.y }
    }

    pub fn op_div(self, other: Pair) -> Pair {
        return Pair { x: self.x / other.x, y: self.y / other.y }
    }

    pub fn op_rem(self, other: Pair) -> Pair {
        return Pair { x: self.x % other.x, y: self.y % other.y }
    }
}

fn combine(a: Pair, b: Pair) -> Pair {
    let added: Pair = a + b
    let subbed: Pair = a - b
    let multiplied: Pair = a * b
    let divided: Pair = a / b
    let remained: Pair = a % b
    return added + subbed + multiplied + divided + remained
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// 同型具名类型没有 `op_add` 时，报「未定义 + 给出可复制的写法」，而不是把
/// 用户引向数值重载的旧文案。
#[test]
fn a_type_without_a_protocol_method_reports_the_missing_definition() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "binary operator `+` is not defined for `Pair`"
    );
    assert_eq!(
        diagnostics[0].labels[0].message.as_deref(),
        Some("expression here")
    );
    assert_eq!(
        diagnostics[0].notes,
        vec![
            "define `fn op_add(self, other: Pair) -> Pair` in an `impl` or `extend` block of `Pair` to make `+` usable on these values".to_string()
        ]
    );
}

/// 协议只要求「左右名义同型 + 方法收一个同型参数」，返回类型由用户方法自己
/// 决定：`+` 完全可以返回 `Int` 之类的非 `Pair` 值。
#[test]
fn the_protocol_method_decides_the_result_type() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(self, other: Pair) -> Int {
        return self.x + other.x
    }
}

fn total(a: Pair, b: Pair) -> Int {
    let sum: Int = a + b
    return sum
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// 接收者重载三种写法都要能承接 `a OP b`：`self` 消费、`&self` 借用、
/// `var self` 可写。`var self` 只在 MIR 层有实际差别（写回原左操作数），
/// 这里先钉住类型检查不把它当成 `self` 的只读副本。
#[test]
fn the_protocol_method_may_consume_borrow_or_mutate_its_receiver() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(self, other: Pair) -> Pair {
        return Pair { x: self.x + other.x, y: self.y + other.y }
    }

    pub fn op_sub(&self, other: Pair) -> Pair {
        return Pair { x: self.x - other.x, y: self.y - other.y }
    }

    pub fn op_mul(var self, other: Pair) -> Pair {
        self.x = self.x * other.x
        self.y = self.y * other.y
        return self
    }
}

fn combine() -> Pair {
    var a = Pair { x: 1, y: 2 }
    let b = Pair { x: 3, y: 4 }
    let added: Pair = a + b
    return added
}

fn subtract() -> Pair {
    var a = Pair { x: 1, y: 2 }
    let b = Pair { x: 3, y: 4 }
    let subbed: Pair = a - b
    return subbed
}

fn multiply() -> Pair {
    var a = Pair { x: 1, y: 2 }
    let b = Pair { x: 3, y: 4 }
    let multiplied: Pair = a * b
    return multiplied
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// 泛型接收者（`extend [T] Pair[T]`）：块泛型由接收者的类型参数钉死，
/// 所以 `Pair[Int] + Pair[Int]` 的结果就是 `Pair[Int]`，不会残留 `T`。
#[test]
fn a_generic_receiver_instantiates_the_protocol_method() {
    let diagnostics = diagnostics(
        r#"
struct Pair[T] { first: T, second: T }

extend [T] Pair[T] {
    pub fn op_add(self, other: Pair[T]) -> Pair[T] {
        return other
    }
}

fn combine_ints(a: Pair[Int], b: Pair[Int]) -> Pair[Int] {
    let sum: Pair[Int] = a + b
    return sum
}

fn combine_bools(a: Pair[Bool], b: Pair[Bool]) -> Pair[Bool] {
    let merged: Pair[Bool] = a + b
    return merged
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// 泛型接收者的两个操作数必须是同一组实参：`Pair[Int] + Pair[Bool]` 不构成
/// 同一具名类型，仍走数值操作数的既有诊断（协议只接左右同型）。
#[test]
fn generic_operands_must_share_their_type_arguments() {
    let diagnostics = diagnostics(
        r#"
struct Pair[T] { first: T, second: T }

extend [T] Pair[T] {
    pub fn op_add(self, other: Pair[T]) -> Pair[T] {
        return other
    }
}

fn combine(a: Pair[Int], b: Pair[Bool]) -> Pair[Int] {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert!(
        diagnostics[0].message.contains("expects numeric operands"),
        "got {:?}",
        diagnostics[0].message
    );
}

/// 协议方法没有接收者时，`a OP b` 无法把左操作数接到第一个参数上。
#[test]
fn a_protocol_method_without_a_receiver_is_rejected() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(other: Pair) -> Pair {
        return other
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_add` must take `self` or `&self` as its first parameter"
    );
}

/// 右操作数必须正好对应一个非默认参数。
#[test]
fn a_protocol_method_must_take_exactly_one_right_operand() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(self) -> Pair {
        return self
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_add` must take exactly one parameter besides its receiver, found 0"
    );
}

/// `a OP b` 没有「省略右操作数」的写法，所以协议方法的右操作数参数不能带默认值。
#[test]
fn a_protocol_method_cannot_default_its_right_operand() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

pub const ZERO_PAIR: Pair = Pair { x: 0, y: 0 }

extend Pair {
    pub fn op_add(self, other: Pair = ZERO_PAIR) -> Pair {
        return other
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_add` cannot default its right-operand parameter"
    );
}

/// 右操作数参数类型与 `b` 不兼容时，报签名问题而不是笼统的「未定义」。
#[test]
fn a_protocol_method_with_a_mismatched_right_operand_is_rejected() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }
struct Other { z: Int }

extend Pair {
    pub fn op_add(self, other: Other) -> Pair {
        return self
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_add` expects `Other` as its right operand, found `Pair`"
    );
}

/// 多个 `extend` 块各给一个同名协议方法时，不猜、直接报歧义。
#[test]
fn two_candidate_protocol_methods_are_reported_as_ambiguous() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_add(self, other: Pair) -> Pair {
        return other
    }
}

extend Pair {
    pub fn op_add(self, other: Pair) -> Pair {
        return self
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "ambiguous method `op_add` on type `Pair`; multiple matching methods found"
    );
}

/// 内建语义永远优先：数值算术不查协议表，`String + String` 仍是内建拼接。
/// 这条用例保证协议钩子没有把内建类型卷进成员查找（否则 `Int + Int` 会先去找
/// `op_add` 并因为「没有方法」而报错）。
#[test]
fn builtin_arithmetic_and_string_concatenation_stay_builtin() {
    let diagnostics = diagnostics(
        r#"
fn numeric(a: Int, b: Int) -> Int {
    let sum: Int = a + b
    return sum + a - b
}

fn concatenated(a: String, b: String) -> String {
    let joined: String = a + b
    return joined
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// 普通方法名不参与协议：`fn add` 存在并不能让 `+` 通过。
///
/// 前缀 `op_` 是**声明**：只有 `op_add` 才让 `+` 可用。若按方法名裸匹配，
/// 任何名为 `add` 的既有方法都会被悄悄劫持成操作符，用户完全无法预期。
#[test]
fn a_method_with_a_plain_name_does_not_enable_the_operator() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn add(self, other: Pair) -> Pair {
        return Pair { x: self.x + other.x, y: self.y + other.y }
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "binary operator `+` is not defined for `Pair`"
    );
}

/// 同包内协议方法不需要 `pub`：可见性规则与普通方法一致（包内可见）。
///
/// 跨包只认 `pub fn op_add`（M4.2b，`.qi` 通道按 M1 的 `is_public` 过滤）；
/// 本切片先钉住同包这一半：`fn op_add` 没有 `pub` 也能驱动 `+`。
#[test]
fn a_protocol_method_does_not_need_pub_inside_its_package() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    fn op_add(self, other: Pair) -> Pair {
        return Pair { x: self.x + other.x, y: self.y + other.y }
    }
}

fn sum(a: Pair, b: Pair) -> Pair {
    return a + b
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

// ---------------------------------------------------------------------------
// M4.2b: comparison operators (`< <= > >=`) and the cross-package channel.
//
// Comparison operators reuse the same protocol table as arithmetic, but the
// method must return `Bool`: the result is what a condition consumes, so an
// `Int`-returning `op_lt` is a user error the checker reports at the `a < b`
// expression. The cross-package half is exercised through
// `analyze_with_imported_methods`, which mirrors `ql check` resolving methods
// from dependency `.qi` interface tables (`Ty::Import` operands).
// ---------------------------------------------------------------------------

#[test]
fn comparison_operators_lower_to_protocol_methods() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int, y: Int }

extend Pair {
    pub fn op_lt(&self, other: Pair) -> Bool {
        return self.x < other.x
    }

    pub fn op_le(&self, other: Pair) -> Bool {
        return self.x <= other.x
    }

    pub fn op_gt(&self, other: Pair) -> Bool {
        return self.x > other.x
    }

    pub fn op_ge(&self, other: Pair) -> Bool {
        return self.x >= other.x
    }
}

fn ordered(a: Pair, b: Pair) -> Bool {
    let less: Bool = a < b
    let less_equal: Bool = a <= b
    let greater: Bool = a > b
    let greater_equal: Bool = a >= b
    if less {
        return true
    }
    if greater {
        return false
    }
    return less_equal && greater_equal
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}

/// A comparison protocol method that does not return `Bool` is rejected at the
/// operator expression, with the fix spelled out in a note.
#[test]
fn a_comparison_protocol_method_must_return_bool() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int }

extend Pair {
    pub fn op_lt(&self, other: Pair) -> Int {
        return self.x
    }
}

fn ordered(a: Pair, b: Pair) -> Bool {
    return a < b
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_lt` must return `Bool` for `<`, found `Int`"
    );
    assert_eq!(
        diagnostics[0].labels[0].message.as_deref(),
        Some("expression here")
    );
    assert_eq!(
        diagnostics[0].notes,
        vec![
            "comparison operators produce a boolean; change the return type of `op_lt` to `Bool`"
                .to_string()
        ]
    );
}

/// `==`/`!=` are still built-in, so `op_eq` is reserved rather than silently
/// ignored or half-wired into the protocol.
#[test]
fn declaring_a_reserved_equality_method_is_rejected() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int }

extend Pair {
    pub fn op_eq(&self, other: Pair) -> Bool {
        return self.x < other.x
    }
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_eq` is reserved but not implemented"
    );
    assert_eq!(
        diagnostics[0].labels[0].message.as_deref(),
        Some("reserved operator method declared here")
    );
    assert!(
        diagnostics[0].notes[0].contains("built-in structural equality"),
        "got {:?}",
        diagnostics[0].notes
    );
}

/// Any other `op_`-prefixed name is a mistake, not an extension point: the
/// diagnostic lists the nine recognized protocol methods.
#[test]
fn an_unknown_operator_prefixed_method_is_rejected() {
    let diagnostics = diagnostics(
        r#"
struct Pair { x: Int }

extend Pair {
    pub fn op_foo(&self, other: Pair) -> Pair {
        return other
    }
}
"#,
    );

    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "`op_foo` is not an operator protocol method"
    );
    assert_eq!(
        diagnostics[0].labels[0].message.as_deref(),
        Some("unknown operator method declared here")
    );
    assert!(
        diagnostics[0].notes[0].starts_with("recognized operator protocol methods are"),
        "got {:?}",
        diagnostics[0].notes
    );
}

// ---------------------------------------------------------------------------
// Cross-package channel: operands are `Ty::Import` values and methods come
// from the dependency `.qi` method table (`ImportedMethodTable`).
// ---------------------------------------------------------------------------

const IMPORTED_POINT: &str = "dep.Point";

fn imported_method(
    name: &str,
    params: Vec<ImportedType>,
    ret: Option<ImportedType>,
    is_public: bool,
) -> ImportedMethod {
    ImportedMethod {
        name: name.to_owned(),
        receiver: Some(ReceiverKind::ReadOnly),
        params,
        ret,
        is_public,
        type_generics: Vec::new(),
        origin: ImportedMethodOrigin {
            type_path: IMPORTED_POINT.to_owned(),
            package: "dep".to_owned(),
            source_path: "src/lib.ql".to_owned(),
            line: 7,
        },
    }
}

fn imported_builtin(name: &str) -> ImportedType {
    ImportedType::Builtin(ql_typeck::builtin_type(name).expect("builtin type name"))
}

/// The `.qi` spells the dependency's own types with their short name
/// (`other: Point`), which is what the interface writer emits today.
fn short_point_ty() -> ImportedType {
    ImportedType::TypePath {
        path: "Point".to_owned(),
        args: Vec::new(),
    }
}

fn point_operator_table(methods: Vec<ImportedMethod>) -> ImportedMethodTable {
    let mut table = ImportedMethodTable::new();
    table.insert_type(IMPORTED_POINT);
    for method in methods {
        table.push_method(IMPORTED_POINT, method);
    }
    table
}

fn imported_arithmetic_source() -> &'static str {
    "use dep.Point\n\nfn add(a: Point, b: Point) -> Int {\n    return a + b\n}\n"
}

fn imported_comparison_source() -> &'static str {
    "use dep.Point\n\nfn less(a: Point, b: Point) -> Bool {\n    return a < b\n}\n"
}

#[test]
fn imported_operator_methods_drive_arithmetic_and_comparison() {
    let table = point_operator_table(vec![
        imported_method(
            "op_add",
            vec![short_point_ty()],
            Some(imported_builtin("Int")),
            true,
        ),
        imported_method(
            "op_lt",
            vec![short_point_ty()],
            Some(imported_builtin("Bool")),
            true,
        ),
    ]);

    let messages = imported_method_diagnostic_messages(imported_arithmetic_source(), &table);
    assert!(messages.is_empty(), "arithmetic: {messages:?}");
    let messages = imported_method_diagnostic_messages(imported_comparison_source(), &table);
    assert!(messages.is_empty(), "comparison: {messages:?}");
}

/// An interface may also spell the operand with the fully qualified path; both
/// spellings name the same type.
#[test]
fn a_fully_qualified_imported_operand_type_is_compatible() {
    let table = point_operator_table(vec![imported_method(
        "op_add",
        vec![ImportedType::TypePath {
            path: IMPORTED_POINT.to_owned(),
            args: Vec::new(),
        }],
        Some(imported_builtin("Int")),
        true,
    )]);

    let messages = imported_method_diagnostic_messages(imported_arithmetic_source(), &table);
    assert!(messages.is_empty(), "got {messages:?}");
}

#[test]
fn an_imported_comparison_method_must_return_bool() {
    let table = point_operator_table(vec![imported_method(
        "op_lt",
        vec![short_point_ty()],
        Some(imported_builtin("Int")),
        true,
    )]);

    let (_, result) = support::analyze_with_imported_methods(imported_comparison_source(), &table);
    let diagnostics = result.into_diagnostics();
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "operator protocol method `op_lt` must return `Bool` for `<`, found `Int`"
    );
    assert!(
        diagnostics[0]
            .notes
            .iter()
            .any(|note| note.contains("is declared in package `dep` at src/lib.ql:7")),
        "got {:?}",
        diagnostics[0].notes
    );
}

#[test]
fn a_private_imported_operator_method_is_reported() {
    let table = point_operator_table(vec![imported_method(
        "op_add",
        vec![short_point_ty()],
        Some(imported_builtin("Int")),
        false,
    )]);

    let messages = imported_method_diagnostic_messages(imported_arithmetic_source(), &table);
    assert_eq!(
        messages,
        vec!["method `op_add` on type `dep.Point` is private to package `dep`".to_string()]
    );
}

#[test]
fn ambiguous_imported_operator_methods_are_reported() {
    let table = point_operator_table(vec![
        imported_method(
            "op_add",
            vec![short_point_ty()],
            Some(imported_builtin("Int")),
            true,
        ),
        imported_method(
            "op_add",
            vec![short_point_ty()],
            Some(imported_builtin("Int")),
            true,
        ),
    ]);

    let (_, result) = support::analyze_with_imported_methods(imported_arithmetic_source(), &table);
    let diagnostics = result.into_diagnostics();
    assert_eq!(diagnostics.len(), 1, "got {diagnostics:?}");
    assert_eq!(
        diagnostics[0].message,
        "ambiguous method `op_add` on type `dep.Point`; multiple matching methods found"
    );
    assert_eq!(
        diagnostics[0]
            .notes
            .iter()
            .filter(|note| note.starts_with("candidate "))
            .count(),
        2
    );
}

#[test]
fn a_missing_imported_operator_method_is_reported() {
    let table = point_operator_table(Vec::new());

    let messages = imported_method_diagnostic_messages(imported_arithmetic_source(), &table);
    assert_eq!(
        messages,
        vec!["binary operator `+` is not defined for `dep.Point`".to_string()]
    );
}

#[test]
fn an_imported_operator_method_with_the_wrong_operand_type_is_reported() {
    let table = point_operator_table(vec![imported_method(
        "op_add",
        vec![ImportedType::TypePath {
            path: "Other".to_owned(),
            args: Vec::new(),
        }],
        Some(imported_builtin("Int")),
        true,
    )]);

    let messages = imported_method_diagnostic_messages(imported_arithmetic_source(), &table);
    assert_eq!(
        messages,
        vec![
            "operator protocol method `op_add` expects `Other` as its right operand, found `dep.Point`"
                .to_string()
        ]
    );
}

/// Built-in comparisons still short-circuit before the protocol lookup.
#[test]
fn builtin_comparisons_stay_builtin() {
    let diagnostics = diagnostics(
        r#"
fn ordered(a: Int, b: Int) -> Bool {
    if a < b {
        return true
    }
    if a <= b {
        return true
    }
    if a > b {
        return false
    }
    return a >= b
}
"#,
    );

    assert_eq!(diagnostics, Vec::new(), "got {diagnostics:?}");
}
