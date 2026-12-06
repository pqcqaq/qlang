mod support;

use support::diagnostics;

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
