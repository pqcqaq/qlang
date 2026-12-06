mod support;

use support::{
    TempDir, expect_empty_stderr, expect_success, ql_command, run_command_capture, workspace_root,
};

fn write_project(prefix: &str, dependency: &str) -> TempDir {
    let temp = TempDir::new(prefix);
    std::fs::create_dir_all(temp.path().join("dep/src")).expect("create dependency source tree");
    std::fs::create_dir_all(temp.path().join("app/src")).expect("create package source tree");
    temp.write("dep/qlang.toml", "[package]\nname = \"dep\"\n");
    temp.write("dep/src/lib.ql", dependency);
    temp.write(
        "app/qlang.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\ndep = \"../dep\"\n",
    );
    temp
}

fn emit_dependency_interface(workspace_root: &std::path::Path, temp: &TempDir) {
    let mut command = ql_command(workspace_root);
    command.current_dir(temp.path());
    command
        .args(["project", "emit-interface"])
        .arg(temp.path().join("dep/qlang.toml"));
    let output = run_command_capture(
        &mut command,
        "`ql project emit-interface` dependency with imported type methods",
    );
    expect_success(
        "emit-imported-type-method-interface",
        "`ql project emit-interface` for the dependency of an imported type method package",
        &output,
    )
    .expect("the dependency interface should be emitted");
}

fn check_app(workspace_root: &std::path::Path, temp: &TempDir) -> std::process::Output {
    let mut command = ql_command(workspace_root);
    command.arg("check").arg(temp.path().join("app"));
    run_command_capture(
        &mut command,
        "`ql check` package using an imported type's methods",
    )
}

const BAG_DEPENDENCY: &str = "\
pub struct Bag {
    pub value: Int,
}

impl Bag {
    pub fn push(var self, amount: Int) -> Void {
        self.value = self.value + amount
        return
    }

    pub fn len(&self) -> Int {
        return self.value
    }

    fn secret(&self) -> Int {
        return 99
    }
}
";

#[test]
fn check_accepts_method_calls_through_an_imported_type() {
    let workspace_root = workspace_root();
    let temp = write_project("ql-check-imported-type-methods", BAG_DEPENDENCY);
    temp.write(
        "app/src/main.ql",
        "\
use dep.Bag

fn main() -> Int {
    var bag: Bag = Bag { value: 0 }
    bag.push(7)
    bag.push(9)
    return bag.len()
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let output = check_app(&workspace_root, &temp);
    let (stdout, stderr) = expect_success(
        "check-imported-type-methods",
        "`ql check` package calling an imported type's methods",
        &output,
    )
    .expect("methods of an imported type should check without a method import");
    expect_empty_stderr(
        "check-imported-type-methods",
        "`ql check` package calling an imported type's methods",
        &stderr,
    )
    .expect("imported type method discovery should not print stderr");
    assert!(
        stdout.contains("ok:"),
        "expected the checked module in stdout, got {stdout:?}"
    );
}

#[test]
fn check_reports_an_unknown_method_of_an_imported_type() {
    let workspace_root = workspace_root();
    let temp = write_project("ql-check-imported-type-unknown-method", BAG_DEPENDENCY);
    temp.write(
        "app/src/main.ql",
        "\
use dep.Bag

fn main() -> Int {
    var bag: Bag = Bag { value: 0 }
    return bag.missing(1)
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let output = check_app(&workspace_root, &temp);
    let (_stdout, stderr) = support::expect_exit_code(
        "check-imported-type-unknown-method",
        "`ql check` package calling a method its imported type does not define",
        &output,
        1,
    )
    .expect("an unknown method of an imported type should fail the check");
    assert!(
        stderr.contains("unknown member `missing` on type `dep.Bag`"),
        "expected the unknown member diagnostic, got {stderr:?}"
    );
    assert!(
        stderr.contains("main.ql:5:12"),
        "expected the diagnostic on the member access, got {stderr:?}"
    );
}

#[test]
fn check_reports_ambiguous_methods_defined_twice_in_the_dependency() {
    let workspace_root = workspace_root();
    let mut dependency = BAG_DEPENDENCY.to_owned();
    dependency.push_str(
        "\
extend Bag {
    pub fn total(&self) -> Int {
        return self.value + 1
    }
}

extend Bag {
    pub fn total(&self) -> Int {
        return self.value + 2
    }
}
",
    );
    let temp = write_project("ql-check-imported-type-ambiguous-method", &dependency);
    temp.write(
        "app/src/main.ql",
        "\
use dep.Bag

fn main() -> Int {
    var bag: Bag = Bag { value: 0 }
    return bag.total()
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let output = check_app(&workspace_root, &temp);
    let (_stdout, stderr) = support::expect_exit_code(
        "check-imported-type-ambiguous-method",
        "`ql check` package calling an imported type method the dependency defines twice",
        &output,
        1,
    )
    .expect("an ambiguous imported type method should fail the check");
    assert!(
        stderr.contains("ambiguous method `total` on type `dep.Bag`"),
        "expected the ambiguity diagnostic, got {stderr:?}"
    );
    assert!(
        stderr.contains("candidate 1") && stderr.contains("candidate 2"),
        "expected both candidates in the ambiguity diagnostic, got {stderr:?}"
    );
    assert!(
        stderr.contains("keep exactly one of them"),
        "expected the actionable resolution note, got {stderr:?}"
    );
}

#[test]
fn check_does_not_expose_private_dependency_methods() {
    let workspace_root = workspace_root();
    let temp = write_project("ql-check-imported-type-private-method", BAG_DEPENDENCY);
    temp.write(
        "app/src/main.ql",
        "\
use dep.Bag

fn main() -> Int {
    var bag: Bag = Bag { value: 0 }
    return bag.secret()
}
",
    );
    emit_dependency_interface(&workspace_root, &temp);

    let output = check_app(&workspace_root, &temp);
    let (_stdout, stderr) = support::expect_exit_code(
        "check-imported-type-private-method",
        "`ql check` package calling a private method of an imported type",
        &output,
        1,
    )
    .expect("a private dependency method should not be callable through the type import");
    assert!(
        stderr.contains("unknown member `secret` on type `dep.Bag`"),
        "expected the private method to stay out of the interface, got {stderr:?}"
    );
}
