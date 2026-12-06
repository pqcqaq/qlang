//! Black-box regression for the compiler surface that the self-hosting roadmap
//! already lists as usable.
//!
//! Every case here builds a real executable through `ql build --emit exe`,
//! runs it, and checks the process exit code (and stdout where the case
//! prints). The negative cases go through `ql check` and pin the diagnostic
//! text. The goal is to freeze the surface that later stages rely on, so a
//! future change that silently breaks it fails here instead of failing much
//! later in the roadmap.

mod support;

use std::path::Path;
use std::process::Command;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    expect_stderr_contains, expect_success, ql_command, run_command_capture, workspace_root,
};

/// One end-to-end case: source, expected process exit code, expected stdout.
struct SurfaceCase {
    name: &'static str,
    source: &'static str,
    expected_exit: i32,
    expected_stdout: &'static str,
}

#[test]
fn recursive_functions_while_loops_and_defer_ordering_run() {
    let workspace_root = workspace_root();
    if !toolchain_available("recursive function surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "repeat-control",
        source: r#"
extern "c" fn putchar(value: Int)

fn fib(n: Int) -> Int {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

fn is_even(n: Int) -> Bool {
    if n == 0 {
        return true
    }
    return is_odd(n - 1)
}

fn is_odd(n: Int) -> Bool {
    if n == 0 {
        return false
    }
    return is_even(n - 1)
}

fn cleanup_order() -> Int {
    defer putchar(65)
    defer putchar(66)
    putchar(67)
    return 0
}

fn main() -> Int {
    var total = 0
    var index = 0
    while index < 5 {
        total = total + index;
        index = index + 1;
    }
    defer putchar(90)
    let order = cleanup_order()
    if is_even(4) {
        total = total + 1;
    }
    return fib(6) + total + order
}
"#,
        expected_exit: 19,
        expected_stdout: "CBAZ",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "recursive function surface regressions",
    );
}

#[test]
fn nested_struct_fields_flow_by_value() {
    let workspace_root = workspace_root();
    if !toolchain_available("nested struct surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "nested-struct",
        source: r#"
struct Inner {
    v: Int,
}

struct Outer {
    inner: Inner,
    label: String,
}

fn make(v: Int) -> Outer {
    return Outer { inner: Inner { v: v }, label: "tag" }
}

fn bump(o: Outer) -> Outer {
    var next = o
    next.inner = Inner { v: o.inner.v + 1 }
    return next
}

fn score(o: Outer) -> Int {
    return o.inner.v + make(1).inner.v
}

fn main() -> Int {
    var o = make(4)
    let chained = o.inner.v + bump(o).inner.v
    o.inner.v = o.inner.v + 2
    return chained + score(o)
}
"#,
        expected_exit: 16,
        expected_stdout: "",
    }];

    assert_cases_run(&workspace_root, &cases, "nested struct surface regressions");
}

#[test]
fn fixed_size_arrays_index_assignment_and_returns() {
    let workspace_root = workspace_root();
    if !toolchain_available("fixed-size array surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "fixed-array",
        source: r#"
fn make_matrix() -> [[Int; 2]; 2] {
    return [[1, 2], [3, 4]]
}

fn make_row() -> [Int; 3] {
    return [7, 8, 9]
}

fn sum_row(row: [Int; 3]) -> Int {
    return row[0] + row[1] + row[2]
}

fn main() -> Int {
    var matrix = make_matrix()
    matrix[0][1] = 10;
    matrix[1] = [20, 30];
    var row = make_row()
    row[2] = row[0] + row[1];
    return matrix[0][1] + matrix[1][0] + matrix[1][1] + sum_row(row)
}
"#,
        expected_exit: 90,
        expected_stdout: "",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "fixed-size array surface regressions",
    );
}

#[test]
fn enum_payload_matches_and_totality_run() {
    let workspace_root = workspace_root();
    if !toolchain_available("enum payload match surface regression") {
        return;
    }

    let cases = [
        SurfaceCase {
            name: "match-arms",
            source: r#"
enum Shape {
    Dot,
    Line(Int),
    Box(Int, Int),
}

struct Cell {
    tag: Int,
    weight: Int,
}

fn by_literal(value: Int) -> Int {
    return match value {
        0 => 10,
        1 => 20,
        _ => 30,
    }
}

fn by_bool(value: Bool) -> Int {
    return match value {
        true => 1,
        false => 2,
    }
}

fn by_string(value: String) -> Int {
    return match value {
        "alpha" => 3,
        "beta" => 4,
        _ => 5,
    }
}

fn by_payload(shape: Shape) -> Int {
    return match shape {
        Shape.Dot => 6,
        Shape.Line(length) => length + 7,
        Shape.Box(width, height) => width * height,
    }
}

fn by_guard(shape: Shape) -> Int {
    return match shape {
        Shape.Line(length) if length > 5 => 100,
        Shape.Line(_) => 8,
        _ => 9,
    }
}

fn by_nesting(shape: Shape, flag: Bool) -> Int {
    return match flag {
        true => match shape {
            Shape.Dot => 7,
            _ => 8,
        },
        false => match shape {
            Shape.Box(width, height) => width + height,
            _ => 0,
        },
    }
}

fn by_struct(cell: Cell) -> Int {
    return match cell {
        Cell { tag, weight } => tag + weight,
    }
}

fn main() -> Int {
    return by_literal(1)
        + by_bool(true)
        + by_string("beta")
        + by_payload(Shape.Line(3))
        + by_payload(Shape.Box(2, 4))
        + by_guard(Shape.Line(9))
        + by_guard(Shape.Line(2))
        + by_nesting(Shape.Dot, true)
        + by_nesting(Shape.Box(2, 6), false)
        + by_struct(Cell { tag: 1, weight: 5 })
}
"#,
            expected_exit: 172,
            expected_stdout: "",
        },
        SurfaceCase {
            name: "match-total",
            source: r#"
enum Mode {
    Fast,
    Slow,
}

fn speed(mode: Mode) -> Int {
    return match mode {
        Mode.Fast => 3,
        Mode.Slow => 1,
    }
}

fn main() -> Int {
    return speed(Mode.Fast) + speed(Mode.Slow)
}
"#,
            expected_exit: 4,
            expected_stdout: "",
        },
    ];

    assert_cases_run(
        &workspace_root,
        &cases,
        "enum payload match surface regressions",
    );
}

#[test]
fn match_and_if_expressions_produce_values() {
    let workspace_root = workspace_root();
    if !toolchain_available("match and if expression surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "expr-forms",
        source: r#"
enum Grade {
    Low,
    High(Int),
}

fn score(value: Int) -> Int {
    return match value {
        0 => 10,
        _ => 20,
    }
}

fn graded(grade: Grade) -> Int {
    return match grade {
        Grade.Low => 1,
        Grade.High(weight) => weight,
    }
}

fn pick(flag: Bool, value: Int) -> Int {
    let chosen = if flag { value } else { value + 100 }
    return chosen
}

fn main() -> Int {
    let from_if = if 1 < 2 { 4 } else { 8 }
    let from_match = match true {
        true => 5,
        false => 9,
    }
    return score(0) + graded(Grade.High(3)) + pick(true, 2) + from_if + from_match
}
"#,
        expected_exit: 24,
        expected_stdout: "",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "match and if expression surface regressions",
    );
}

#[test]
fn trait_impl_and_extend_methods_run() {
    let workspace_root = workspace_root();
    if !toolchain_available("trait impl and extend surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "trait-extend",
        source: r#"
trait Score {
    fn score(self) -> Int
}

struct Counter {
    value: Int,
}

impl Score for Counter {
    fn score(self) -> Int {
        return self.value * 2
    }
}

extend Counter {
    fn bump(self, delta: Int) -> Int {
        return self.value + delta
    }
}

fn main() -> Int {
    let counter = Counter { value: 5 };
    return counter.score() + counter.bump(3)
}
"#,
        expected_exit: 18,
        expected_stdout: "",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "trait impl and extend surface regressions",
    );
}

#[test]
fn extern_c_malloc_and_unsafe_blocks_run() {
    let workspace_root = workspace_root();
    if !toolchain_available("extern c heap surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "extern-heap",
        source: r#"
extern "c" {
    fn malloc(size: Int) -> Int
    fn free(pointer: Int)
}

fn allocate() -> Int {
    let pointer = unsafe {
        malloc(8)
    }
    unsafe {
        free(pointer)
    }
    if pointer > 0 {
        return 3
    }
    return 4
}

fn main() -> Int {
    return allocate()
}
"#,
        expected_exit: 3,
        expected_stdout: "",
    }];

    assert_cases_run(&workspace_root, &cases, "extern c heap surface regressions");
}

#[test]
fn generic_direct_call_specialization_runs() {
    let workspace_root = workspace_root();
    if !toolchain_available("generic specialization surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "generic-call",
        source: r#"
fn identity[T](value: T) -> T {
    return value
}

fn arr_len[T, N](values: [T; N]) -> Int {
    return N
}

fn pick_first[T](values: [T; 3]) -> T {
    return values[0]
}

fn main() -> Int {
    return identity(7) + arr_len([1, 2, 3]) + pick_first([4, 5, 6]) + identity(2)
}
"#,
        expected_exit: 16,
        expected_stdout: "",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "generic specialization surface regressions",
    );
}

#[test]
fn function_values_flow_through_indirect_calls() {
    let workspace_root = workspace_root();
    if !toolchain_available("function value surface regression") {
        return;
    }

    let cases = [SurfaceCase {
        name: "function-value",
        source: r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn triple(value: Int) -> Int {
    return value * 3
}

fn apply_twice(f: (Int) -> Int, value: Int) -> Int {
    return f(f(value))
}

fn main() -> Int {
    let first = add_one;
    let second = triple;
    return apply_twice(first, 4) + apply_twice(second, 2)
}
"#,
        expected_exit: 24,
        expected_stdout: "",
    }];

    assert_cases_run(
        &workspace_root,
        &cases,
        "function value surface regressions",
    );
}

#[test]
fn result_and_option_surface_is_check_only() {
    let workspace_root = workspace_root();
    if !toolchain_available("result and option surface regression") {
        return;
    }

    let temp = TempDir::new("ql-selfhost-result");
    let mut failures = Vec::new();

    let checkable = r#"
use std.result.{Result}
use std.option.{Option}

fn halve(value: Int) -> Result[Int, Int] {
    if value % 2 == 0 {
        return Result.Ok(value / 2)
    }
    return Result.Err(7)
}

fn passthrough(value: Int) -> Result[Int, Int] {
    let halved: Int = halve(value)?
    return Result.Ok(halved)
}

fn positive(value: Int) -> Option[Int] {
    if value > 0 {
        return Option.Some(value)
    }
    return Option.None
}

fn main() -> Int {
    return 0
}
"#;
    if let Err(message) = check_source(&workspace_root, &temp, "result-option-check", checkable) {
        failures.push(message);
    }

    let lowered = r#"
use std.option.{Option}

fn positive(value: Int) -> Option[Int] {
    if value > 0 {
        return Option.Some(value)
    }
    return Option.None
}

fn main() -> Int {
    let probe = positive(1)
    return 1
}
"#;
    if let Err(message) =
        expect_build_rejection(&workspace_root, &temp, "result-option-build", lowered)
    {
        failures.push(message);
    }

    assert!(
        failures.is_empty(),
        "result and option surface regressions:\n\n{}",
        failures.join("\n\n")
    );
}

#[test]
fn unsupported_surface_reports_documented_diagnostics() {
    let workspace_root = workspace_root();
    if !toolchain_available("unsupported surface regression") {
        return;
    }

    let temp = TempDir::new("ql-selfhost-neg");
    let mut failures = Vec::new();

    // Each entry lists alternatives: the diagnostic must contain every group,
    // and may match any one fragment inside a group.
    let cases: [(&str, &str, &[&[&str]]); 7] = [
        (
            // Dereference parses now. What still rejects is using it outside
            // an unsafe block, or on a value that is not a raw pointer.
            "deref-outside-unsafe",
            "fn main() -> Int {\n    var value = 1;\n    let p: *mut Int = unsafe { &value };\n    let v = *p;\n    return v\n}\n",
            &[&["dereferencing a raw pointer requires an `unsafe` block"]],
        ),
        (
            "deref-non-pointer",
            "fn main() -> Int {\n    let p = 0;\n    let v = unsafe { *p };\n    return v\n}\n",
            &[&["only raw pointers can be dereferenced"]],
        ),
        (
            // `s[0]` indexes a `String` now; assigning through it is what
            // still rejects, because `String` bytes are read-only.
            "string-index-assignment",
            "fn main() -> Int {\n    let s = \"abc\";\n    s[0] = 97\n    return 0\n}\n",
            &[&["assignment through indexing is not supported yet"]],
        ),
        (
            "string-member",
            "fn main() -> Int {\n    let s = \"abc\";\n    return s.len()\n}\n",
            &[&["unknown member `len` on type `String`"]],
        ),
        (
            // `String + String` is a built-in concatenation since M4.1; mixing
            // a `String` with a number still rejects with the original numeric
            // operator diagnostic.
            "string-plus-int",
            "fn main() -> Int {\n    let a = \"x\";\n    let b = 1;\n    return a + b\n}\n",
            &[&["expects numeric operands"]],
        ),
        (
            "char-literal",
            "fn main() -> Int {\n    let c = 'a';\n    return 0\n}\n",
            &[&["unexpected character"]],
        ),
        (
            // Closure literals are rejected before codegen; the parser only
            // ever promised "not supported", so either wording is accepted.
            "closure-literal",
            "fn main() -> Int {\n    let f = |x: Int| x;\n    return 0\n}\n",
            &[&["unexpected", "expected expression"]],
        ),
    ];

    for (name, source, groups) in cases {
        if let Err(message) = expect_check_rejection(&workspace_root, &temp, name, source, groups) {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "unsupported surface regressions:\n\n{}",
        failures.join("\n\n")
    );
}

fn toolchain_available(context: &str) -> bool {
    if discover_toolchain(&ToolchainOptions::default()).is_err() {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    }
    true
}

fn assert_cases_run(workspace_root: &Path, cases: &[SurfaceCase], failure_header: &str) {
    let mut failures = Vec::new();
    for case in cases {
        if let Err(message) = run_surface_case(workspace_root, case) {
            failures.push(message);
        }
    }

    assert!(
        failures.is_empty(),
        "{failure_header}:\n\n{}",
        failures.join("\n\n")
    );
}

fn run_surface_case(workspace_root: &Path, case: &SurfaceCase) -> Result<(), String> {
    let temp = TempDir::new(&format!("ql-selfhost-{}", case.name));
    let source_path = temp.write("main.ql", case.source);
    let output_path = executable_output_path(temp.path(), "artifact");

    let mut build_command = ql_command(workspace_root);
    build_command
        .arg("build")
        .arg(&source_path)
        .args(["--emit", "exe"])
        .arg("-o")
        .arg(&output_path);
    let build_output = run_command_capture(
        &mut build_command,
        format!("`ql build --emit exe` for {}", case.name),
    );
    let (build_stdout, build_stderr) = expect_success(case.name, "build", &build_output)?;

    let expected_build_stdout = format!("wrote executable: {}", output_path.display());
    if build_stdout.trim() != expected_build_stdout || !build_stderr.trim().is_empty() {
        return Err(format!(
            "[{}] unexpected successful build output\n--- expected stdout ---\n{}\n--- actual stdout ---\n{}\n--- stderr ---\n{}",
            case.name, expected_build_stdout, build_stdout, build_stderr
        ));
    }
    expect_file_exists(case.name, &output_path, "built executable", "build")?;

    let mut run_command = Command::new(&output_path);
    run_command.current_dir(workspace_root);
    let run_output = run_command_capture(
        &mut run_command,
        format!("built executable for {}", case.name),
    );
    let (run_stdout, run_stderr) = expect_exit_code(
        case.name,
        "runtime executable",
        &run_output,
        case.expected_exit,
    )?;

    if run_stdout != case.expected_stdout {
        return Err(format!(
            "[{}] expected runtime stdout `{}`, got `{}`",
            case.name, case.expected_stdout, run_stdout
        ));
    }
    expect_silent_output(case.name, "executable run", "", &run_stderr)?;

    Ok(())
}

fn check_source(
    workspace_root: &Path,
    temp: &TempDir,
    name: &str,
    source: &str,
) -> Result<(), String> {
    let source_path = temp.write(&format!("{name}.ql"), source);
    let mut command = ql_command(workspace_root);
    command.arg("check").arg(&source_path);
    let output = run_command_capture(&mut command, format!("`ql check` for {name}"));
    let (stdout, _stderr) = expect_success(name, "`ql check`", &output)?;
    if !stdout.contains("ok:") {
        return Err(format!(
            "[{name}] expected `ql check` to report ok, got:\n{stdout}"
        ));
    }
    Ok(())
}

fn expect_check_rejection(
    workspace_root: &Path,
    temp: &TempDir,
    name: &str,
    source: &str,
    fragment_groups: &[&[&str]],
) -> Result<(), String> {
    let source_path = temp.write(&format!("{name}.ql"), source);
    let mut command = ql_command(workspace_root);
    command.arg("check").arg(&source_path);
    let output = run_command_capture(&mut command, format!("`ql check` for {name}"));
    let (_stdout, stderr) = expect_exit_code(name, "`ql check`", &output, 1)?;
    for alternatives in fragment_groups {
        if alternatives
            .iter()
            .any(|fragment| stderr.contains(fragment))
        {
            continue;
        }
        return Err(format!(
            "[{name}] expected `ql check` stderr to contain one of {:?}, got:\n{stderr}",
            alternatives
        ));
    }
    Ok(())
}

fn expect_build_rejection(
    workspace_root: &Path,
    temp: &TempDir,
    name: &str,
    source: &str,
) -> Result<(), String> {
    let source_path = temp.write(&format!("{name}.ql"), source);
    let output_path = executable_output_path(temp.path(), "rejected");
    let mut command = ql_command(workspace_root);
    command
        .arg("build")
        .arg(&source_path)
        .args(["--emit", "exe"])
        .arg("-o")
        .arg(&output_path);
    let output = run_command_capture(&mut command, format!("`ql build --emit exe` for {name}"));
    let (_stdout, stderr) = expect_exit_code(name, "`ql build --emit exe`", &output, 1)?;
    expect_stderr_contains(
        name,
        "`ql build --emit exe`",
        &stderr,
        "LLVM IR backend foundation does not support return type `std.option.Option[Int]` yet",
    )
}
