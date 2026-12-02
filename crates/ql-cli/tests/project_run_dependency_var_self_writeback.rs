mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, workspace_root,
};

fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = discover_toolchain(&ToolchainOptions::default()) else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// A dependency `var self` method must write through to the caller's place.
///
/// The call reaches the exporting package through the bridge: the importing
/// package's forwarder takes the receiver and the exporting package's export
/// wrapper dereferences it before calling the method. The receiver must stay a
/// *place* through that chain; when it was lowered as a value the wrapper
/// passed a temporary copy and the method's write landed there instead of in the
/// caller's binding, which showed up as the caller reading the unchanged field
/// while the method returned the bumped one.
#[test]
fn run_package_path_keeps_a_dependency_var_self_write() {
    if !toolchain_available("`ql run` dependency `var self` write test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-var-self-write",
        "pub struct Counter {\n    pub tally: Int,\n}\n\nimpl Counter {\n    pub fn bump(var self) -> Int {\n        self.tally = self.tally + 1\n        return self.tally\n    }\n}\n\npub fn counter() -> Counter {\n    let made: Counter = Counter { tally: 0 }\n    return made\n}\n",
        "use dep.Counter as Counter\nuse dep.counter as counter\n\nfn main() -> Int {\n    var held: Counter = counter()\n    let bumped: Int = held.bump()\n    let seen: Int = held.tally\n    return bumped * 10 + seen\n}\n",
    );

    expect_dependency_run_project_exits(
        "project-run-dependency-var-self-write",
        "package path run with a dependency `var self` method",
        "`ql run` dependency `var self` write",
        &fixture,
        11,
    );
}

/// The same write through an explicit pointer in one file.
///
/// `(*address).bump()` used to lower the dereference to a temporary holding a
/// copy of the pointee, so the second call did not see the first one's write
/// and the caller's own field never changed.
#[test]
fn run_single_file_keeps_a_var_self_write_through_a_pointer() {
    if !toolchain_available("`ql run` pointer `var self` write test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-file-pointer-var-self-write");
    let source_path = temp.write(
        "demo.ql",
        "struct Counter {\n    pub tally: Int,\n}\n\nimpl Counter {\n    pub fn bump(var self) -> Int {\n        self.tally = self.tally + 1\n        return self.tally\n    }\n}\n\nfn main() -> Int {\n    var held: Counter = Counter { tally: 0 }\n    var address: *mut Counter = unsafe { &held }\n    let first: Int = unsafe { (*address).bump() }\n    let second: Int = unsafe { (*address).bump() }\n    let after: Int = held.tally\n    return first * 100 + second * 10 + after\n}\n",
    );
    let output_path = executable_output_path(&temp.path().join("target/ql/debug"), "demo");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&source_path);
    let output = run_command_capture(&mut command, "`ql run` pointer `var self` write");
    let (stdout, stderr) = expect_exit_code(
        "project-run-file-pointer-var-self-write",
        "single-file pointer `var self` write run",
        &output,
        122,
    )
    .expect("both `var self` calls should write through to the pointee");
    expect_silent_output(
        "project-run-file-pointer-var-self-write",
        "single-file pointer `var self` write run",
        &stdout,
        &stderr,
    )
    .expect("single-file pointer `var self` write run should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-file-pointer-var-self-write",
        &output_path,
        "single-file pointer `var self` write executable",
        "single-file pointer `var self` write run",
    )
    .expect("single-file `ql run` pointer `var self` write should leave the built executable");
}

/// The export wrapper's shape, in one file: a function that takes the receiver
/// by pointer, rebinds it with `var`, and calls the method through the rebound
/// binding.
#[test]
fn run_single_file_keeps_a_var_self_write_through_a_rebound_pointer() {
    if !toolchain_available("`ql run` rebound pointer `var self` write test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-file-rebound-var-self-write");
    let source_path = temp.write(
        "demo.ql",
        "struct Counter {\n    pub tally: Int,\n}\n\nimpl Counter {\n    pub fn bump(var self) -> Int {\n        self.tally = self.tally + 1\n        return self.tally\n    }\n}\n\nfn wrapper(receiver: *mut Counter) -> Int {\n    var bridge_receiver = receiver\n    return unsafe { (*bridge_receiver).bump() }\n}\n\nfn main() -> Int {\n    var held: Counter = Counter { tally: 0 }\n    let bumped: Int = wrapper(unsafe { &held })\n    let seen: Int = held.tally\n    return bumped * 10 + seen\n}\n",
    );
    let output_path = executable_output_path(&temp.path().join("target/ql/debug"), "demo");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&source_path);
    let output = run_command_capture(&mut command, "`ql run` rebound pointer `var self` write");
    let (stdout, stderr) = expect_exit_code(
        "project-run-file-rebound-var-self-write",
        "single-file rebound pointer `var self` write run",
        &output,
        11,
    )
    .expect("a rebound pointer receiver should still write through to the caller's place");
    expect_silent_output(
        "project-run-file-rebound-var-self-write",
        "single-file rebound pointer `var self` write run",
        &stdout,
        &stderr,
    )
    .expect("single-file rebound pointer `var self` write run should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-file-rebound-var-self-write",
        &output_path,
        "single-file rebound pointer `var self` write executable",
        "single-file rebound pointer `var self` write run",
    )
    .expect(
        "single-file `ql run` rebound pointer `var self` write should leave the built executable",
    );
}
