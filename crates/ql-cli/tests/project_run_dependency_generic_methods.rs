mod support;

use ql_driver::{ToolchainOptions, discover_toolchain};
use support::{
    TempDir, executable_output_path, expect_exit_code, expect_file_exists, expect_silent_output,
    ql_command, run_command_capture, static_library_output_path, workspace_root,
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

/// A dependency may declare methods on `impl[T] SomeType[T]`. Those methods have
/// no single receiver type, so they cannot cross the package boundary as one
/// `extern "c"` forwarder per method; the consumer used to see no member at all.
/// The bridge mirrors the dependency's generic `impl` block into the consumer, so
/// one mirrored block serves every instantiation the consumer uses.
#[test]
fn run_package_path_supports_methods_on_a_dependency_generic_type() {
    if !toolchain_available("`ql run` generic dependency type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-dependency-methods");
    let dep_root = temp.path().join("vecs");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the generic method test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the generic method test");

    temp.write(
        "vecs/qlang.toml",
        r#"
[package]
name = "vecs"
"#,
    );
    temp.write(
        "vecs/src/lib.ql",
        r#"
extern "c" {
    fn malloc(bytes: Int) -> *mut U8
}

pub struct Vec[T] {
    store: *mut T,
    length: Int,
    cap: Int,
}

impl[T] Vec[T] {
    pub fn len(self) -> Int {
        return self.length
    }

    pub fn capacity(self) -> Int {
        return self.cap
    }
}

pub fn make(length: Int) -> Vec[Int] {
    let store = malloc(8 * length) as *mut Int
    return Vec { store: store, length: length, cap: length }
}

pub fn make_bool(length: Int) -> Vec[Bool] {
    let store = malloc(8 * length) as *mut Bool
    return Vec { store: store, length: length, cap: length }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
vecs = "../vecs"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use vecs.make as make
use vecs.make_bool as make_bool
use vecs.Vec as Vec

fn main() -> Int {
    let ints: Vec[Int] = make(4)
    let flags: Vec[Bool] = make_bool(4)
    return ints.len() + flags.len() + ints.capacity() - 4 + 34
}
"#,
    );

    let dep_output = static_library_output_path(&dep_root.join("target/ql/debug"), "lib");
    let interface_output = dep_root.join("vecs.qi");
    let executable_output = executable_output_path(&project_root.join("target/ql/debug"), "main");

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` generic dependency type methods");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-dependency-methods",
        "package path run calling methods of a dependency's generic type",
        &output,
        42,
    )
    .expect("`ql run` should bridge methods declared on `impl[T] Vec[T]`");
    expect_silent_output(
        "project-run-generic-dependency-methods",
        "package path run calling methods of a dependency's generic type",
        &stdout,
        &stderr,
    )
    .expect("the generic method program should leave stdout/stderr to the program");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &interface_output,
        "synced dependency interface",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should emit the dependency interface");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &dep_output,
        "dependency package artifact",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should build the dependency package artifact");
    expect_file_exists(
        "project-run-generic-dependency-methods",
        &executable_output,
        "package executable",
        "package path run calling methods of a dependency's generic type",
    )
    .expect("the generic method program should emit the executable artifact");
}

/// A method that names the block's type parameter in its signature crosses the
/// boundary too: `put(var self, value: T)` and `get(self) -> T`. The mirrored
/// `impl[T] Slot[T]` keeps `T`, so the consumer's own monomorphization lowers a
/// body per instantiation it uses. Skipping such a method left the consumer with
/// no member at all (`unknown member `put` on type `Slot[Int]``).
#[test]
fn run_package_path_supports_a_generic_parameter_in_a_method_signature() {
    if !toolchain_available("`ql run` generic signature generic type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-signature-methods");
    let dep_root = temp.path().join("slots");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the generic signature test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the generic signature test");

    temp.write(
        "slots/qlang.toml",
        r#"
[package]
name = "slots"
"#,
    );
    temp.write(
        "slots/src/lib.ql",
        r#"
pub struct Slot[T] {
    value: T,
    writes: Int,
}

impl[T] Slot[T] {
    pub fn new(value: T) -> Slot[T] {
        return Slot { value: value, writes: 1 }
    }

    pub fn put(var self, value: T) -> Bool {
        self.value = value
        self.writes = self.writes + 1
        return true
    }

    pub fn get(self) -> T {
        return self.value
    }

    pub fn write_count(self) -> Int {
        return self.writes
    }
}

/// Keeps an `Int` instantiation inside this package: a generic method body is
/// lowered once per instantiation, and a package that only exports the template
/// has none.
pub fn demo() -> Int {
    var slot: Slot[Int] = Slot.new(20)
    let ok: Bool = slot.put(1)
    return slot.get()
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
slots = "../slots"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use slots.Slot as Slot

fn main() -> Int {
    var slot: Slot[Int] = Slot.new(20)
    let ok: Bool = slot.put(22)
    if !ok {
        return 1
    }
    return slot.get() * 2 - slot.write_count()
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` generic signature generic type methods",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-signature-methods",
        "package path run calling a method whose signature names the block's type parameter",
        &output,
        42,
    )
    .expect("a method naming `T` in its signature should cross the package boundary");
    expect_silent_output(
        "project-run-generic-signature-methods",
        "package path run calling a method whose signature names the block's type parameter",
        &stdout,
        &stderr,
    )
    .expect("the generic signature program should leave stdout/stderr to the program");
}

/// The return side on its own: `unwrap(self) -> T` beside an associated
/// function that also returns the type (`new(value: T) -> Holder[T]`).
#[test]
fn run_package_path_supports_a_generic_return_type_without_a_generic_parameter() {
    if !toolchain_available("`ql run` generic return type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-return-methods");
    let dep_root = temp.path().join("holders");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the generic return test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the generic return test");

    temp.write(
        "holders/qlang.toml",
        r#"
[package]
name = "holders"
"#,
    );
    temp.write(
        "holders/src/lib.ql",
        r#"
pub struct Holder[T] {
    value: T,
}

impl[T] Holder[T] {
    pub fn new(value: T) -> Holder[T] {
        return Holder { value: value }
    }

    pub fn unwrap(self) -> T {
        return self.value
    }
}

pub fn make(value: Int) -> Holder[Int] {
    return Holder.new(value)
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
holders = "../holders"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use holders.Holder as Holder
use holders.make as make

fn main() -> Int {
    let held: Holder[Int] = make(21)
    return held.unwrap() * 2
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` generic return type method");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-return-methods",
        "package path run calling a method returning the block's type parameter",
        &output,
        42,
    )
    .expect("a method returning `T` should cross the package boundary");
    expect_silent_output(
        "project-run-generic-return-methods",
        "package path run calling a method returning the block's type parameter",
        &stdout,
        &stderr,
    )
    .expect("the generic return program should leave stdout/stderr to the program");
}

/// The mirrored `impl` keeps the dependency's type parameter, so a method on a
/// type whose layout depends on that parameter (`Pair[T] { first: T }`) crosses
/// the boundary too: the consumer instantiates it like any other generic.
#[test]
fn run_package_path_supports_a_method_on_a_layout_dependent_generic_type() {
    if !toolchain_available("`ql run` layout-dependent generic type method test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-layout-methods");
    let dep_root = temp.path().join("pairs");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the layout-dependent generic method test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the layout-dependent generic method test");

    temp.write(
        "pairs/qlang.toml",
        r#"
[package]
name = "pairs"
"#,
    );
    temp.write(
        "pairs/src/lib.ql",
        r#"
pub struct Pair[T] {
    first: T,
    second: Int,
}

impl[T] Pair[T] {
    pub fn second_value(self) -> Int {
        return self.second
    }
}

pub fn make(first: Int, second: Int) -> Pair[Int] {
    return Pair { first: first, second: second }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
pairs = "../pairs"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use pairs.make as make
use pairs.Pair as Pair

fn main() -> Int {
    let pair: Pair[Int] = make(39, 3)
    return pair.second_value() + 39
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` layout-dependent generic type methods",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-layout-methods",
        "package path run calling methods of a layout-dependent dependency generic type",
        &output,
        42,
    )
    .expect("a method on `Pair[T] { first: T }` should cross the package boundary");
    expect_silent_output(
        "project-run-generic-layout-methods",
        "package path run calling methods of a layout-dependent dependency generic type",
        &stdout,
        &stderr,
    )
    .expect("the layout-dependent generic program should leave stdout/stderr to the program");
}

/// A dependency that only exports the template — no local instantiation anywhere —
/// may still be built and consumed. A generic `impl` block is lowered once per
/// instantiation, so a library with none has no body to emit for those methods;
/// the consumer mirrors the block and instantiates it on its own side.
#[test]
fn run_package_path_builds_a_dependency_that_only_exports_a_generic_impl() {
    if !toolchain_available("`ql run` generic template-only dependency test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-template-only");
    let dep_root = temp.path().join("pairs");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the template-only test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the template-only test");

    temp.write(
        "pairs/qlang.toml",
        r#"
[package]
name = "pairs"
"#,
    );
    temp.write(
        "pairs/src/lib.ql",
        r#"
pub struct Pair[T] {
    left: T,
    right: T,
}

impl[T] Pair[T] {
    pub fn make(left: T, right: T) -> Pair[T] {
        return Pair { left: left, right: right }
    }

    pub fn peek(self) -> T {
        return self.right
    }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
pairs = "../pairs"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use pairs.Pair as Pair

fn main() -> Int {
    let pair: Pair[Int] = Pair.make(20, 22)
    return pair.peek()
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` template-only generic dependency");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-template-only",
        "package path run against a dependency that only exports a generic impl template",
        &output,
        22,
    )
    .expect("a dependency with no local instantiation should still build and be callable");
    expect_silent_output(
        "project-run-generic-template-only",
        "package path run against a dependency that only exports a generic impl template",
        &stdout,
        &stderr,
    )
    .expect("the template-only program should leave stdout/stderr to the program");
}

/// One generic type may be used at two instantiations in one consumer. Both calls
/// name an associated function (`Slot.make`), which carries no receiver, so the
/// instantiation is chosen by the type the call result is bound to; before this
/// the backend could not pick one and rejected the whole call.
#[test]
fn run_package_path_supports_two_instantiations_of_one_generic_type() {
    if !toolchain_available("`ql run` two-instantiation generic type test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-generic-two-instantiations");
    let dep_root = temp.path().join("slots");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the two-instantiation test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the two-instantiation test");

    temp.write(
        "slots/qlang.toml",
        r#"
[package]
name = "slots"
"#,
    );
    temp.write(
        "slots/src/lib.ql",
        r#"
pub struct Slot[T] {
    value: T,
}

impl[T] Slot[T] {
    pub fn make(value: T) -> Slot[T] {
        return Slot { value: value }
    }

    pub fn get(self) -> T {
        return self.value
    }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
slots = "../slots"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use slots.Slot as Slot

fn main() -> Int {
    let number: Slot[Int] = Slot.make(40)
    let flag: Slot[Bool] = Slot.make(true)
    let sum: Int = number.get() + 2
    if flag.get() {
        return sum
    }
    return 0
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(&mut command, "`ql run` two instantiations");
    let (stdout, stderr) = expect_exit_code(
        "project-run-generic-two-instantiations",
        "package path run instantiating one dependency generic type at two types",
        &output,
        42,
    )
    .expect("one generic type should be usable at two instantiations in one consumer");
    expect_silent_output(
        "project-run-generic-two-instantiations",
        "package path run instantiating one dependency generic type at two types",
        &stdout,
        &stderr,
    )
    .expect("the two-instantiation program should leave stdout/stderr to the program");
}

/// A dependency's `extend String` method may name a type only that package can
/// see: one it declares (`Byte`) or one it imports (`std.option`'s `Option`).
/// The bridge copies the signature into the consumer, so the consumer must end up
/// able to name both. Before the fix the copied `extend` method and its
/// `extern "c"` declaration spelled `Byte` / `Option` with nothing behind them,
/// and the consumer failed with `unresolved type` for each.
#[test]
fn run_package_path_supports_a_dependency_extend_method_naming_a_dependency_type() {
    if !toolchain_available("`ql run` dependency builtin extend method return type test") {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-project-run-builtin-extend-method-return-types");
    let dep_root = temp.path().join("bytes");
    let project_root = temp.path().join("app");
    std::fs::create_dir_all(dep_root.join("src"))
        .expect("create dependency source tree for the builtin extend method return type test");
    std::fs::create_dir_all(project_root.join("src"))
        .expect("create app source tree for the builtin extend method return type test");

    // The stdlib package is named by an absolute path: a relative one resolved
    // from the temp directory would walk back into this workspace's own
    // `stdlib/packages` and cycle.
    temp.write(
        "bytes/qlang.toml",
        &format!(
            r#"
[package]
name = "bytes"

[dependencies]
"std.option" = "{}"
"#,
            // TOML reads `\` as an escape, so the Windows path goes in with
            // forward slashes.
            workspace_root
                .join("stdlib/packages/option")
                .display()
                .to_string()
                .replace('\\', "/")
        ),
    );
    temp.write(
        "bytes/src/lib.ql",
        r#"
use std.option.Option as Option

pub struct Byte {
    value: Int,
}

extend String {
    pub fn first_byte(self) -> Byte {
        return Byte { value: 40 }
    }

    pub fn first_byte_or_none(self, found: Bool) -> Option[Byte] {
        if found {
            return Option.Some(Byte { value: 2 })
        }
        return Option.None
    }
}
"#,
    );
    temp.write(
        "app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
bytes = "../bytes"
"#,
    );
    temp.write(
        "app/src/main.ql",
        r#"
use bytes.String.{first_byte, first_byte_or_none}

fn main() -> Int {
    let text = "A"
    let first = text.first_byte()
    return match text.first_byte_or_none(true) {
        Option.Some(second) => first.value + second.value,
        Option.None => 0,
    }
}
"#,
    );

    let mut command = ql_command(&workspace_root);
    command.current_dir(temp.path());
    command.args(["run"]).arg(&project_root);
    let output = run_command_capture(
        &mut command,
        "`ql run` dependency builtin extend method return types",
    );
    let (stdout, stderr) = expect_exit_code(
        "project-run-builtin-extend-method-return-types",
        "package path run calling a dependency's `extend String` method returning a dependency type",
        &output,
        42,
    )
    .expect("an `extend String` method returning a dependency type should cross the package boundary");
    expect_silent_output(
        "project-run-builtin-extend-method-return-types",
        "package path run calling a dependency's `extend String` method returning a dependency type",
        &stdout,
        &stderr,
    )
    .expect("the builtin extend method return type program should leave stdout/stderr to the program");
}
