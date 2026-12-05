//! 隐式泛型 `extend` 块的类型检查：`extend [Int; N]` 与 `extend [T, N] [T; N]`
//! 的泛型参数没有写在块头，而是从目标类型里读出来。类型检查必须在调用点按
//! 接收者类型把这些参数替换掉，否则方法体里的 `return N`、`self[N - 1]`
//! 和返回类型 `T` 都还是未替换的泛型名。

mod support;

use support::diagnostic_messages;

fn assert_no_diagnostics(source: &str) {
    let diagnostics = diagnostic_messages(source);
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics, got {diagnostics:?}"
    );
}

#[test]
fn accepts_an_implicit_length_parameter_extend_block() {
    assert_no_diagnostics(
        r#"
extend [Int; N] {
    pub fn head(self) -> Int {
        return self[0]
    }

    pub fn tail(self) -> Int {
        return self[N - 1]
    }

    pub fn count(self) -> Int {
        return N
    }
}

fn main() -> Int {
    let numbers: [Int; 3] = [7, 8, 9]
    return numbers.head() * 100 + numbers.tail() * 10 + numbers.count()
}
"#,
    );
}

#[test]
fn substitutes_the_block_type_parameter_from_the_receiver() {
    assert_no_diagnostics(
        r#"
extend [T, N] [T; N] {
    pub fn first(self) -> T {
        return self[0]
    }
}

fn main() -> Int {
    let numbers: [Int; 3] = [7, 8, 9]
    let flags: [Bool; 2] = [true, false]
    let first_number: Int = numbers.first()
    let first_flag: Bool = flags.first()
    if first_flag {
        return first_number
    }
    return 0
}
"#,
    );
}

#[test]
fn rejects_an_extend_method_on_a_mismatched_element_type() {
    let messages = diagnostic_messages(
        r#"
extend [Int; N] {
    pub fn head(self) -> Int {
        return self[0]
    }
}

fn main() -> Int {
    let flags: [Bool; 2] = [true, false]
    return flags.head()
}
"#,
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unknown member `head`")),
        "{messages:#?}"
    );
}
