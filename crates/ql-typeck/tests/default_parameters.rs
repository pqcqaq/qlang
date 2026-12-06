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
fn accepts_calls_that_omit_trailing_defaulted_arguments() {
    assert_no_diagnostics(
        r#"
fn greet(name: String, greeting: String = "hello") -> String {
    return greeting
}

fn main() -> String {
    return greet("world")
}
"#,
    );
}

#[test]
fn accepts_calls_that_supply_defaulted_arguments_positionally() {
    assert_no_diagnostics(
        r#"
fn scale(value: Int, factor: Int = 2, offset: Int = 0) -> Int {
    return value * factor + offset
}

fn main() -> Int {
    return scale(3, 4, 5) + scale(6)
}
"#,
    );
}

#[test]
fn accepts_named_arguments_that_mix_defaults_and_explicit_values() {
    assert_no_diagnostics(
        r#"
fn make(width: Int, height: Int = 10, label: String = "box") -> Int {
    return width + height
}

fn main() -> Int {
    return make(width: 1, label: "wide") + make(width: 2, height: 3) + make(width: 4)
}
"#,
    );
}

#[test]
fn accepts_module_level_constants_as_default_values() {
    assert_no_diagnostics(
        r#"
const DEFAULT_RETRIES: Int = 3

fn retry(attempts: Int = DEFAULT_RETRIES) -> Int {
    return attempts
}

fn main() -> Int {
    return retry()
}
"#,
    );
}

#[test]
fn accepts_unit_enum_variants_as_default_values() {
    assert_no_diagnostics(
        r#"
enum Mode {
    Fast,
    Slow,
}

fn run(mode: Mode = Mode.Fast) -> Int {
    return 0
}

fn main() -> Int {
    return run()
}
"#,
    );
}

#[test]
fn accepts_default_parameters_on_extend_methods() {
    assert_no_diagnostics(
        r#"
struct Counter {
    value: Int,
}

extend Counter {
    fn add(self, amount: Int = 1) -> Int {
        return self.value + amount
    }
}

fn main() -> Int {
    let counter = Counter { value: 0 }
    return counter.add() + counter.add(2)
}
"#,
    );
}

#[test]
fn reports_missing_required_arguments_before_a_defaulted_parameter() {
    let diagnostics = diagnostic_messages(
        r#"
fn build(width: Int, height: Int = 10) -> Int {
    return width + height
}

fn main() -> Int {
    return build()
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message == "missing argument `width`"),
        "expected a missing argument diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_non_constant_default_values() {
    let diagnostics = diagnostic_messages(
        r#"
fn random() -> Int {
    return 4
}

fn pick(value: Int = random()) -> Int {
    return value
}

fn main() -> Int {
    return pick()
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message == "default parameter value must be a constant expression"),
        "expected a non-constant default diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_default_values_that_do_not_match_the_parameter_type() {
    let diagnostics = diagnostic_messages(
        r#"
fn label(text: String = 1) -> String {
    return text
}

fn main() -> String {
    return label()
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message.starts_with("default parameter value has type mismatch")),
        "expected a default value type mismatch, got {diagnostics:?}"
    );
}

#[test]
fn reports_default_values_on_generic_parameter_types() {
    let diagnostics = diagnostic_messages(
        r#"
fn fill[T](value: T = 0) -> T {
    return value
}

fn main() -> Int {
    return fill()
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "a default parameter value cannot be used with a generic parameter type"),
        "expected a generic default diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_default_values_in_trait_declarations() {
    let diagnostics = diagnostic_messages(
        r#"
trait Handler {
    fn handle(self, code: Int = 0) -> Int;
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message
                == "default parameter values are not supported on trait declarations"),
        "expected a trait default diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_default_values_on_extern_functions() {
    let diagnostics = diagnostic_messages(
        r#"
extern "c" {
    fn read(fd: Int = 0) -> Int
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message
                == "default parameter values are not supported on extern functions"),
        "expected an extern default diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_default_values_on_trait_implementation_methods() {
    let diagnostics = diagnostic_messages(
        r#"
trait Handler {
    fn handle(self, code: Int) -> Int;
}

struct Device {
    id: Int,
}

impl Handler for Device {
    fn handle(self, code: Int = 0) -> Int {
        return self.id + code
    }
}

fn main() -> Int {
    return 0
}
"#,
    );

    assert!(
        diagnostics.iter().any(|message| message
            == "default parameter values are not supported on trait implementation methods"),
        "expected a trait impl default diagnostic, got {diagnostics:?}"
    );
}

#[test]
fn reports_duplicate_named_arguments() {
    let diagnostics = diagnostic_messages(
        r#"
fn scale(value: Int, factor: Int = 2) -> Int {
    return value * factor
}

fn main() -> Int {
    return scale(value: 1, value: 2)
}
"#,
    );

    assert!(
        diagnostics
            .iter()
            .any(|message| message == "duplicate named call argument `value`"),
        "expected a duplicate argument diagnostic, got {diagnostics:?}"
    );
}
