mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::project_run_dependencies::{
    expect_dependency_run_project_exits, write_dependency_run_project,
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

/// A dependency `&self` method must be callable through a read-only binding.
///
/// The call reaches the exporting package through the bridge: the importing
/// package's forwarder takes `&self` and the exporting package's export wrapper
/// takes a `*const` receiver before calling the method. Nothing is written, so the
/// caller may hold the value in a `let` binding, in a struct field, or call on a
/// temporary — all of which a `var self` method refuses.
#[test]
fn run_package_path_calls_a_dependency_ref_self_method() {
    if !toolchain_available("`ql run` dependency `&self` call test") {
        return;
    }

    let fixture = write_dependency_run_project(
        "ql-project-run-dependency-ref-self-call",
        "pub struct Counter {\n    pub tally: Int,\n}\n\nimpl Counter {\n    pub fn tally_of(&self) -> Int {\n        return self.tally\n    }\n\n    pub fn plus(&self, extra: Int) -> Int {\n        return self.tally_of() + extra\n    }\n}\n\npub fn counter(start: Int) -> Counter {\n    let made: Counter = Counter { tally: start }\n    return made\n}\n",
        "use dep.Counter as Counter\nuse dep.counter as counter\n\nfn main() -> Int {\n    let held: Counter = counter(3)\n    let seen: Int = held.tally_of()\n    let more: Int = held.plus(4)\n    let direct: Int = counter(5).tally_of()\n    return seen * 6 + more * 3 + direct\n}\n",
    );

    expect_dependency_run_project_exits(
        "project-run-dependency-ref-self-call",
        "package path run with a dependency `&self` method",
        "`ql run` dependency `&self` call",
        &fixture,
        44,
    );
}
