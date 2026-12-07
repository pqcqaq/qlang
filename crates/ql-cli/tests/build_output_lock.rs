//! 构建产物写锁的跨进程行为测试。
//!
//! 这些用例直接启动多个 `ql.exe` 进程，验证 ql-driver 的锁目录在「并发构建同一产物」
//! 与「持有者被强杀留下遗留锁」两种场景下的表现：前者必须串行且都成功，后者必须被
//! 自动回收，而不是让后续构建等满 120s 后失败。

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use support::{TempDir, ql_command, workspace_root};

const EXAMPLE_SOURCE: &str = "ramdon_tests/executable_examples/01_sync_minimal.ql";
const LOCK_TIMEOUT_ENV: &str = "QLANG_BUILD_OUTPUT_LOCK_TIMEOUT_MS";
const LOCK_DIAGNOSTICS_ENV: &str = "QLANG_BUILD_OUTPUT_LOCK_DIAGNOSTICS";

/// 与 ql-driver `build_output_lock_path` 保持一致的锁目录推导（测试侧独立实现，
/// 避免为了测试而公开内部函数）。
fn build_output_lock_dir(output: &Path) -> PathBuf {
    let parent = output.parent().expect("build output should have a parent");
    let file_name = output
        .file_name()
        .and_then(|name| name.to_str())
        .expect("build output should have a utf-8 file name");
    let sanitized = file_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    parent.join(format!(".{sanitized}.ql-build.lock"))
}

fn build_command(root: &Path, output: &Path) -> Command {
    let mut command = ql_command(root);
    command.args([
        "build",
        EXAMPLE_SOURCE,
        "--emit",
        "llvm-ir",
        "--output",
        &output.to_string_lossy(),
    ]);
    command
}

fn spawn_and_reap_short_lived_process() -> u32 {
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("cmd");
        command.args(["/C", "exit"]);
        command
    };
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("sh");
        command.args(["-c", "true"]);
        command
    };
    #[cfg(not(any(windows, unix)))]
    compile_error!("cross-process lock tests need a short-lived child process on this platform");
    let mut child = command.spawn().expect("spawn short-lived process");
    let pid = child.id();
    child.wait().expect("reap short-lived process");
    pid
}

fn stderr_of(output: &std::process::Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn concurrent_processes_building_the_same_artifact_both_succeed() {
    let root = workspace_root();
    let dir = TempDir::new("ql-cli-build-output-lock-concurrent");
    let output = dir.path().join("out/main.ll");
    fs::create_dir_all(output.parent().expect("output parent")).expect("create output dir");
    let lock_dir = build_output_lock_dir(&output);

    let first = build_command(&root, &output)
        .spawn()
        .expect("spawn first ql build");
    // 让第一个进程先进入构建窗口，第二个进程随后争用同一把锁。
    std::thread::sleep(Duration::from_millis(30));
    let second = build_command(&root, &output)
        .spawn()
        .expect("spawn second ql build");

    let first = first.wait_with_output().expect("wait for first ql build");
    let second = second.wait_with_output().expect("wait for second ql build");
    assert!(
        first.status.success(),
        "first concurrent build failed: {}",
        stderr_of(&first)
    );
    assert!(
        second.status.success(),
        "second concurrent build failed: {}",
        stderr_of(&second)
    );
    assert!(
        output.is_file(),
        "both builds should leave the artifact behind"
    );
    assert!(
        !lock_dir.exists(),
        "the build output lock directory must be released after both processes exit"
    );
}

#[test]
fn stale_lock_from_dead_process_is_reclaimed_by_next_build() {
    let root = workspace_root();
    let dir = TempDir::new("ql-cli-build-output-lock-stale");
    let output = dir.path().join("out/main.ll");
    fs::create_dir_all(output.parent().expect("output parent")).expect("create output dir");
    let lock_dir = build_output_lock_dir(&output);
    fs::create_dir_all(&lock_dir).expect("create stale lock directory");
    let dead_pid = spawn_and_reap_short_lived_process();
    fs::write(
        lock_dir.join("owner"),
        format!(
            "pid={dead_pid}\nprocess_start=0\ncreated_unix=0\nartifact={}\n",
            output.display()
        ),
    )
    .expect("write stale owner metadata");

    let result = build_command(&root, &output)
        .env(LOCK_DIAGNOSTICS_ENV, "1")
        .output()
        .expect("run ql build against a stale lock");

    assert!(
        result.status.success(),
        "build should reclaim stale lock from dead pid {dead_pid}: {}",
        stderr_of(&result)
    );
    assert!(
        output.is_file(),
        "reclaimed build should still produce the artifact"
    );
    let stderr = stderr_of(&result);
    assert!(
        stderr.contains("回收遗留的 ql 构建锁"),
        "expected reclaim diagnostics on stderr, got: {stderr}"
    );
    assert!(
        stderr.contains(&format!("pid={dead_pid}")),
        "reclaim diagnostics should name the stale holder pid, got: {stderr}"
    );
    assert!(!lock_dir.exists(), "stale lock directory should be gone");
}

#[test]
fn live_holder_times_out_with_pid_and_artifact_diagnostics() {
    let root = workspace_root();
    let dir = TempDir::new("ql-cli-build-output-lock-live");
    let output = dir.path().join("out/main.ll");
    fs::create_dir_all(output.parent().expect("output parent")).expect("create output dir");
    let lock_dir = build_output_lock_dir(&output);
    fs::create_dir_all(&lock_dir).expect("create held lock directory");
    let holder_pid = std::process::id();
    fs::write(
        lock_dir.join("owner"),
        format!(
            "pid={holder_pid}\nprocess_start=0\ncreated_unix=0\nartifact={}\n",
            output.display()
        ),
    )
    .expect("write live owner metadata");

    let result = build_command(&root, &output)
        .env(LOCK_TIMEOUT_ENV, "400")
        .output()
        .expect("run ql build while lock is held");

    let stderr = stderr_of(&result);
    assert!(
        !result.status.success(),
        "build must fail while the lock is held"
    );
    assert!(
        stderr.contains("timed out waiting for ql build output lock"),
        "timeout error should be reported, got: {stderr}"
    );
    assert!(
        stderr.contains(&format!("pid={holder_pid}")),
        "timeout error should name the holder pid, got: {stderr}"
    );
    assert!(
        stderr.contains("main.ll"),
        "timeout error should name the locked artifact, got: {stderr}"
    );

    fs::remove_dir_all(&lock_dir).expect("cleanup held lock directory");
    let _ = fs::remove_file(lock_dir.with_file_name(format!(
        "{}.reclaim",
        lock_dir
            .file_name()
            .and_then(|name| name.to_str())
            .expect("lock dir name")
    )));
}
