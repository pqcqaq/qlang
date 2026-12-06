//! ql-runtime 静态库“已有产物是否新鲜”的端到端回归。
//!
//! 背景：解析顺序里的“已有构建产物”曾经无条件复用。`crates/ql-runtime` 更新后，
//! 旧的 `libql_runtime.a` 仍会被静默链进去，把 ABI 缺符号伪装成用户代码错误
//! （`undefined reference to qlrt_*`，2026-12-07 已两次误判）。这里覆盖四条：
//!
//! 1. 预置一个旧 mtime 的假 archive：不需要运行时的普通程序照常构建/运行，且完全
//!    不碰运行时静态库；需要运行时的程序会触发一次自动重建，stderr 出现一行提示，
//!    重建后的产物是真正的 archive；
//! 2. `QLANG_RUNTIME_STATICLIB` 显式覆盖时不做新鲜度判定、不自动重建；
//! 3. 产物比源码新时不调用 cargo（把 `CARGO` 指向不存在的程序也照样成功）；
//! 4. 重新构建写进工程自己的 `CARGO_TARGET_DIR`（用例 1 的重建位置即断言点）。
//!
//! 说明：任务描述里希望 `minimal_build.ql` 的日志也出现重建提示，但它不带任何
//! `RuntimeCapability`，解析器根本不会去解析运行时静态库——这正是“过期运行时产物
//! 不影响普通程序”的体现。所以这里把它拆成两段：`minimal_build` 断言“成功且不触发
//! 任何运行时构建”，重建提示由需要运行时的 `go_handle_join.ql` 断言。

mod support;

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use support::{
    TempDir, expect_empty_stderr, expect_exit_code, expect_stderr_contains, expect_success,
    ql_command, run_command_capture, workspace_root,
};

/// 端到端用例都要求真实的 clang 工具链。
fn toolchain_available(context: &str) -> bool {
    let Ok(_toolchain) = ql_driver::discover_toolchain(&ql_driver::ToolchainOptions::default())
    else {
        eprintln!(
            "skipping {context}: no clang-style compiler found via ql-driver toolchain discovery"
        );
        return false;
    };
    true
}

/// 真实 ql-runtime 静态库；构建不出来（例如没装 MinGW target）时跳过用例。
fn runtime_staticlib_or_skip(context: &str) -> Option<PathBuf> {
    let staticlib = support::fiber_runtime_staticlib();
    if staticlib.is_none() {
        eprintln!("skipping {context}: ql-runtime staticlib unavailable");
    }
    staticlib
}

/// 运行时静态库在当前平台 target 目录里的相对位置（与 `runtime_link` 的查找顺序一致）。
fn runtime_staticlib_path(target_dir: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        target_dir
            .join("x86_64-pc-windows-gnu")
            .join("release")
            .join("libql_runtime.a")
    }
    #[cfg(not(windows))]
    {
        target_dir.join("release").join("libql_runtime.a")
    }
}

/// 2001-09-09：远早于任何一次 checkout，保证被判定为“旧产物”。
const ANCIENT_MTIME_SECONDS: u64 = 1_000_000_000;

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn set_modified(path: &Path, modified: SystemTime) {
    let file = fs::File::options()
        .write(true)
        .open(path)
        .expect("open runtime staticlib to set its mtime");
    file.set_times(fs::FileTimes::new().set_modified(modified))
        .expect("set runtime staticlib mtime");
}

/// 复制一份真实静态库到指定位置并改 mtime，模拟“内容可用但时间戳很旧/很新”的缓存。
fn place_staticlib(real_staticlib: &Path, destination: &Path, modified: SystemTime) {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).expect("create runtime staticlib destination directory");
    }
    fs::copy(real_staticlib, destination).expect("copy real ql-runtime staticlib");
    set_modified(destination, modified);
}

/// `CARGO` 指向不存在的程序：解析器若仍尝试调用 cargo，构建会失败；成功即证明
/// 没有发生“多余构建”。
fn forbid_cargo(command: &mut Command, temp: &TempDir) {
    command.env(
        "CARGO",
        temp.path().join("missing-cargo-for-freshness-test.exe"),
    );
}

/// GNU `ar` archive 的魔数；假的占位文件不会被误认成真静态库。
fn read_magic(path: &Path) -> [u8; 8] {
    let mut magic = [0u8; 8];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .expect("read rebuilt runtime staticlib magic");
    magic
}

fn build_runtime_fixture(workspace_root: &Path, target_dir: &Path, output: &Path) -> Command {
    let mut command = ql_command(workspace_root);
    command.env("CARGO_TARGET_DIR", target_dir);
    command.env_remove("QLANG_RUNTIME_STATICLIB");
    command.args([
        "build",
        "fixtures/codegen/pass/go_handle_join.ql",
        "--emit",
        "exe",
        "--output",
        &output.to_string_lossy(),
    ]);
    command
}

#[test]
fn stale_runtime_staticlib_is_rebuilt_for_runtime_builds() {
    if !toolchain_available("runtime staticlib freshness rebuild test") {
        return;
    }
    if runtime_staticlib_or_skip("runtime staticlib freshness rebuild test").is_none() {
        return;
    }

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-freshness-stale");
    let target_dir = temp.path().join("target");
    let stale = runtime_staticlib_path(&target_dir);
    if let Some(parent) = stale.parent() {
        fs::create_dir_all(parent).expect("create stale runtime staticlib directory");
    }
    fs::write(&stale, b"stale ql-runtime archive placeholder").expect("write stale placeholder");
    set_modified(&stale, at(ANCIENT_MTIME_SECONDS));

    // 1) 不需要运行时的普通程序：过期产物不该影响构建/运行，也不该触发 cargo。
    let plain_executable = temp.path().join("minimal_build.exe");
    let mut plain_build = ql_command(&workspace_root);
    plain_build.env("CARGO_TARGET_DIR", &target_dir);
    forbid_cargo(&mut plain_build, &temp);
    plain_build.args([
        "build",
        "fixtures/codegen/pass/minimal_build.ql",
        "--emit",
        "exe",
        "--output",
        &plain_executable.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut plain_build,
        "`ql build` plain fixture with a stale runtime artifact",
    );
    let (_stdout, stderr) = expect_success(
        "runtime-freshness-stale",
        "plain build with a stale runtime artifact",
        &output,
    )
    .expect("a program that needs no runtime must not be affected by a stale runtime artifact");
    expect_empty_stderr(
        "runtime-freshness-stale",
        "plain build with a stale runtime artifact",
        &stderr,
    )
    .expect("plain builds must not resolve or rebuild the runtime staticlib");
    assert!(
        plain_executable.is_file(),
        "plain build should still produce `{}`",
        plain_executable.display()
    );

    let mut plain_run = ql_command(&workspace_root);
    plain_run.env("CARGO_TARGET_DIR", &target_dir);
    forbid_cargo(&mut plain_run, &temp);
    plain_run.args(["run", "fixtures/codegen/pass/minimal_build.ql"]);
    let output = run_command_capture(
        &mut plain_run,
        "`ql run` plain fixture with a stale runtime artifact",
    );
    let (_stdout, stderr) = expect_exit_code(
        "runtime-freshness-stale",
        "plain run with a stale runtime artifact",
        &output,
        42,
    )
    .expect("plain `ql run` should still exit with the program status");
    expect_empty_stderr(
        "runtime-freshness-stale",
        "plain run with a stale runtime artifact",
        &stderr,
    )
    .expect("plain runs must not resolve or rebuild the runtime staticlib");

    // 2) 需要运行时的程序：过期产物必须触发自动重建，而不是被静默链接。
    let runtime_executable = temp.path().join("go_handle_join.exe");
    let mut runtime_build =
        build_runtime_fixture(&workspace_root, &target_dir, &runtime_executable);
    let output = run_command_capture(
        &mut runtime_build,
        "`ql build` runtime fixture with a stale runtime artifact",
    );
    let (_stdout, stderr) = expect_success(
        "runtime-freshness-stale",
        "runtime build with a stale runtime artifact",
        &output,
    )
    .expect("a stale runtime staticlib should be rebuilt instead of silently reused");
    expect_stderr_contains(
        "runtime-freshness-stale",
        "runtime build with a stale runtime artifact",
        &stderr,
        "自动重新构建",
    )
    .expect("the automatic rebuild should announce itself on stderr");
    assert_eq!(
        &read_magic(&stale),
        b"!<arch>\n",
        "the stale placeholder should be replaced by a real archive at {}",
        stale.display()
    );
    assert!(
        runtime_executable.is_file(),
        "runtime build should produce `{}`",
        runtime_executable.display()
    );

    // 3) 产物已新鲜：再运行不再调用 cargo。
    let mut runtime_run = ql_command(&workspace_root);
    runtime_run.env("CARGO_TARGET_DIR", &target_dir);
    forbid_cargo(&mut runtime_run, &temp);
    runtime_run.args(["run", "fixtures/codegen/pass/go_handle_join.ql"]);
    let output = run_command_capture(
        &mut runtime_run,
        "`ql run` runtime fixture after the rebuild",
    );
    let (_stdout, stderr) = expect_exit_code(
        "runtime-freshness-stale",
        "runtime run after the rebuild",
        &output,
        43,
    )
    .expect("the rebuilt runtime staticlib should link and run");
    expect_empty_stderr(
        "runtime-freshness-stale",
        "runtime run after the rebuild",
        &stderr,
    )
    .expect("a fresh artifact should be reused without rebuilding");
}

#[test]
fn configured_runtime_staticlib_skips_freshness_rebuild() {
    if !toolchain_available("runtime staticlib freshness override test") {
        return;
    }
    let Some(real_staticlib) =
        runtime_staticlib_or_skip("runtime staticlib freshness override test")
    else {
        return;
    };

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-freshness-override");
    // 显式覆盖指向一份 mtime 很旧的副本：如果新鲜度判定抢在覆盖之前生效，
    // 这里就会被自动重建（而重建会调用 cargo，被 `forbid_cargo` 挡住）。
    let configured = temp.path().join("configured").join("libql_runtime.a");
    place_staticlib(&real_staticlib, &configured, at(ANCIENT_MTIME_SECONDS));
    let target_dir = temp.path().join("target");
    let executable = temp.path().join("go_handle_join.exe");

    let mut command = ql_command(&workspace_root);
    command.env("QLANG_RUNTIME_STATICLIB", &configured);
    command.env("CARGO_TARGET_DIR", &target_dir);
    forbid_cargo(&mut command, &temp);
    command.args([
        "build",
        "fixtures/codegen/pass/go_handle_join.ql",
        "--emit",
        "exe",
        "--output",
        &executable.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut command,
        "`ql build` runtime fixture with an explicit QLANG_RUNTIME_STATICLIB",
    );
    let (_stdout, stderr) = expect_success(
        "runtime-freshness-override",
        "build with an explicit runtime staticlib",
        &output,
    )
    .expect("an explicit QLANG_RUNTIME_STATICLIB must win over the freshness check");
    expect_empty_stderr(
        "runtime-freshness-override",
        "build with an explicit runtime staticlib",
        &stderr,
    )
    .expect("an explicit override must not trigger an automatic rebuild");
    assert!(
        !runtime_staticlib_path(&target_dir).exists(),
        "an explicit override should not build anything into CARGO_TARGET_DIR"
    );
    assert!(
        executable.is_file(),
        "build with an explicit override should produce `{}`",
        executable.display()
    );
}

#[test]
fn fresh_runtime_staticlib_is_reused_without_cargo() {
    if !toolchain_available("runtime staticlib freshness reuse test") {
        return;
    }
    let Some(real_staticlib) = runtime_staticlib_or_skip("runtime staticlib freshness reuse test")
    else {
        return;
    };

    let workspace_root = workspace_root();
    let temp = TempDir::new("ql-runtime-freshness-fresh");
    let target_dir = temp.path().join("target");
    let fresh = runtime_staticlib_path(&target_dir);
    // 比 checkout 里所有源码都新（甚至在未来），确保判定为“新鲜”。
    let fresh_mtime = SystemTime::now() + Duration::from_secs(3_600);
    place_staticlib(&real_staticlib, &fresh, fresh_mtime);
    let executable = temp.path().join("go_handle_join.exe");

    let mut build = ql_command(&workspace_root);
    build.env("CARGO_TARGET_DIR", &target_dir);
    forbid_cargo(&mut build, &temp);
    build.env_remove("QLANG_RUNTIME_STATICLIB");
    build.args([
        "build",
        "fixtures/codegen/pass/go_handle_join.ql",
        "--emit",
        "exe",
        "--output",
        &executable.to_string_lossy(),
    ]);
    let output = run_command_capture(
        &mut build,
        "`ql build` runtime fixture with a fresh runtime staticlib",
    );
    let (_stdout, stderr) = expect_success(
        "runtime-freshness-fresh",
        "build with a fresh runtime staticlib",
        &output,
    )
    .expect("a fresh runtime staticlib must be reused; `CARGO` points nowhere");
    expect_empty_stderr(
        "runtime-freshness-fresh",
        "build with a fresh runtime staticlib",
        &stderr,
    )
    .expect("a fresh artifact must not trigger a rebuild notice");
    assert!(
        executable.is_file(),
        "build should produce `{}`",
        executable.display()
    );

    // 直接跑产出的可执行文件，确认链接确实用了这份新鲜产物。
    let mut run = Command::new(&executable);
    run.current_dir(&workspace_root);
    let output = run_command_capture(
        &mut run,
        "run the executable linked against the fresh artifact",
    );
    expect_exit_code(
        "runtime-freshness-fresh",
        "run the executable linked against the fresh artifact",
        &output,
        43,
    )
    .expect("the executable should link against the fresh runtime staticlib and exit 43");
}
