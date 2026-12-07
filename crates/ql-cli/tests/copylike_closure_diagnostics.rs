//! P2b2a: copy-like captures may now be stored in aggregates, returned, and
//! passed to other functions; owning captures (`String`/task handles) and
//! non-copy-like values must still be rejected at `ql check` time with a
//! diagnostic that names the exact escape shape.

mod support;

use support::{TempDir, expect_exit_code, expect_stderr_contains, ql_command, run_command_capture, workspace_root};

struct CopyLikeRejectCase {
    name: &'static str,
    source: &'static str,
    expected_stderr: &'static str,
}

fn copy_like_reject_cases() -> Vec<CopyLikeRejectCase> {
    vec![
        CopyLikeRejectCase {
            name: "moved_local_capture",
            source: r#"
struct Owner { value: Int }

impl Drop for Owner {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let owner = Owner { value: 1 }
    let moved = owner
    let f = (x: Int) => x + owner.value
    return f(2)
}
"#,
            expected_stderr: "local `owner` was used after move",
        },
        CopyLikeRejectCase {
            name: "owning_capture_return",
            source: r#"
fn make() -> (Int) -> Int {
    let tag: String = "x"
    return (x: Int) => if tag == "x" { x + 2 } else { 0 }
}

fn main() -> Int {
    let f = make()
    return f(40)
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be returned yet",
        },
        CopyLikeRejectCase {
            name: "owning_capture_argument",
            source: r#"
fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn main() -> Int {
    let tag: String = "x"
    return apply((x: Int) => if tag == "x" { x + 2 } else { 0 }, 40)
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be passed to another function yet",
        },
        CopyLikeRejectCase {
            name: "owning_capture_struct_field",
            source: r#"
struct Wrap { f: (Int) -> Int }

fn main() -> Int {
    let tag: String = "x"
    let w = Wrap { f: (x: Int) => if tag == "x" { x + 2 } else { 0 } }
    return w.f(40)
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be stored in a struct field yet",
        },
        CopyLikeRejectCase {
            name: "owning_capture_tuple_element",
            source: r#"
fn main() -> Int {
    let tag: String = "x"
    let pair = ((x: Int) => if tag == "x" { x + 2 } else { 0 }, 0)
    return 42
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be stored in a tuple element yet",
        },
        CopyLikeRejectCase {
            name: "owning_capture_array_element",
            source: r#"
fn main() -> Int {
    let tag: String = "x"
    let values = [(x: Int) => if tag == "x" { x + 2 } else { 0 }]
    return values[0](40)
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be stored in an array element yet",
        },
        CopyLikeRejectCase {
            name: "owning_capture_go_task",
            source: r#"
fn apply(g: (Int) -> Int, value: Int) -> Int {
    return g(value)
}

fn main() -> Int {
    let tag: String = "x"
    go apply((x: Int) => if tag == "x" { x + 2 } else { 0 }, 40)
    return 42
}
"#,
            expected_stderr: "a closure that captures an owning value cannot be passed to a `go` task yet",
        },
        CopyLikeRejectCase {
            name: "non_copy_like_value_capture",
            source: r#"
struct Owner { value: Int }

impl Drop for Owner {
    fn drop(move self) -> Void {
        return
    }
}

fn main() -> Int {
    let owner = Owner { value: 1 }
    let f = (x: Int) => x + owner.value
    return f(2)
}
"#,
            expected_stderr: "this closure captures a value that cannot be stored in a closure environment yet",
        },
        CopyLikeRejectCase {
            name: "move_owning_capture",
            source: r#"
fn main() -> Int {
    let tag: String = "x"
    let f = move (x: Int) => if tag == "x" { x + 2 } else { 0 }
    return f(40)
}
"#,
            expected_stderr: "`move` closures can only capture copy-like values yet",
        },
        // P2b2a p15：在 move 之后才捕获（`concat(s, ...)` 这类按值调用之后再用
        // s）必须报"捕获点读到已 move 的 local"。String 在本快照里还没有所有权
        // 硬化（P2b2c/M6c2 才做），按值调用不会记录 move，所以这里用真正可移动
        // 的 Drop struct 锚定检查本身；诊断仍然落在捕获点。
        CopyLikeRejectCase {
            name: "capture_after_move_affine_local",
            source: r#"
struct Guard {
    id: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        return
    }
}

fn take(g: Guard) -> Int {
    return g.id
}

fn main() -> Int {
    let g = Guard { id: 1 }
    let n = take(g)
    let f = () => g.id
    return n + f()
}
"#,
            expected_stderr: "was used after move",
        },
        CopyLikeRejectCase {
            name: "go_capture_after_move",
            source: r#"
struct Guard {
    id: Int,
}

impl Drop for Guard {
    fn drop(move self) -> Void {
        return
    }
}

fn take(g: Guard) -> Int {
    return g.id
}

fn worker(id: Int) -> Int {
    return id + 1
}

fn main() -> Int {
    let g = Guard { id: 1 }
    let n = take(g)
    go worker(g.id)
    return n
}
"#,
            expected_stderr: "was used after move",
        },
    ]
}

#[test]
fn copy_like_closure_diagnostics_match() {
    let workspace_root = workspace_root();
    let temp = TempDir::new("copylike_reject");
    let mut failures = Vec::new();

    for case in copy_like_reject_cases() {
        let source_path = temp.write(&format!("{}.ql", case.name), case.source);
        let output_path = temp.path().join(format!("{}.ll", case.name));
        let mut command = ql_command(&workspace_root);
        command
            .args(["build"])
            .arg(&source_path)
            .args(["--emit", "llvm-ir", "--output"])
            .arg(&output_path);
        let output = run_command_capture(&mut command, format!("build {}", case.name));

        match expect_exit_code(case.name, "build", &output, 1) {
            Ok((_, stderr)) => {
                if let Err(message) =
                    expect_stderr_contains(case.name, "build", &stderr, case.expected_stderr)
                {
                    failures.push(message);
                }
            }
            Err(message) => failures.push(message),
        }
    }

    assert!(
        failures.is_empty(),
        "copy-like closure diagnostic regressions:\n\n{}",
        failures.join("\n\n")
    );
}
