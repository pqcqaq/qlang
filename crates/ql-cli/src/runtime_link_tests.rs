//! `runtime_link` 新鲜度判定的单元测试。
//!
//! 这里不启动 cargo：用临时目录手工造 `<root>/crates/ql-runtime` 源码树和 target
//! 产物，再用 `FileTimes` 精确设置 mtime，钉住“产物旧于源码 = 过期”的边界
//! （mtime 相等算新鲜，源码树缺失算未知/复用）。真正的重建行为由
//! `crates/ql-cli/tests/runtime_link_freshness.rs` 端到端覆盖。

use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ql_driver::{Platform, RuntimeLinkStage};

use ql_runtime::RuntimeCapability;

use super::{
    RUNTIME_STATICLIB_FILE_NAME, RuntimeTarget, newest_runtime_source, resolve_runtime_link_inputs,
    runtime_staticlib_candidates, stale_runtime_staticlib_in,
};

/// 会随 Drop 清理的临时目录。
struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("ql-runtime-link-{prefix}-{unique}"));
        fs::create_dir_all(&path).expect("create runtime link test directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// 设置文件 mtime。测试里要造“几分钟前/几小时后”的产物，不依赖真实等待。
fn set_modified(path: &Path, modified: SystemTime) {
    let file = fs::File::options()
        .write(true)
        .open(path)
        .expect("open test file to set its mtime");
    file.set_times(FileTimes::new().set_modified(modified))
        .expect("set test file mtime");
}

fn write_file(root: &Path, relative: &str, contents: &str, modified: SystemTime) -> PathBuf {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create test file parent directories");
    }
    fs::write(&path, contents).expect("write test file");
    set_modified(&path, modified);
    path
}

/// 造一棵最小可判定的 ql-runtime 源码树：`Cargo.toml` 比 `src/lib.rs` 旧，
/// 让“最新源码”稳定指向 `src/lib.rs`，返回该文件路径。
fn write_runtime_source_tree(root: &Path, newest_seconds: u64) -> PathBuf {
    write_file(
        root,
        "crates/ql-runtime/Cargo.toml",
        "[lib]\ncrate-type = [\"rlib\", \"staticlib\"]\n",
        at(newest_seconds - 10),
    );
    write_file(
        root,
        "crates/ql-runtime/src/lib.rs",
        "pub fn qlrt_probe() {}\n",
        at(newest_seconds),
    )
}

/// 按当前平台布局写一个“已有构建产物”，返回它的路径。
fn write_artifact(target_dir: &Path, modified: SystemTime) -> PathBuf {
    let path = runtime_staticlib_candidates(target_dir, &RuntimeTarget::current())
        .into_iter()
        .next()
        .expect("runtime staticlib candidates should never be empty");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create fake target directory layout");
    }
    fs::write(&path, b"!<arch>\n").expect("write fake runtime staticlib");
    set_modified(&path, modified);
    path
}

#[test]
fn stale_when_artifact_is_older_than_runtime_sources() {
    let temp = TestDir::new("stale");
    let root = temp.path();
    let newest_source = write_runtime_source_tree(root, 2_000_000_000);
    let artifact = write_artifact(&root.join("target"), at(1_000_000_000));

    let stale = stale_runtime_staticlib_in(root, &artifact)
        .expect("an artifact older than the newest source must be reported stale");

    assert_eq!(stale.staticlib, artifact);
    assert_eq!(
        stale.newest_source, newest_source,
        "the notice should point at the source file that made the artifact stale"
    );
}

#[test]
fn fresh_when_artifact_is_newer_than_runtime_sources() {
    let temp = TestDir::new("fresh");
    let root = temp.path();
    write_runtime_source_tree(root, 1_000_000_000);
    let artifact = write_artifact(&root.join("target"), at(2_000_000_000));

    assert!(
        stale_runtime_staticlib_in(root, &artifact).is_none(),
        "an artifact newer than all runtime sources must be reused without rebuilding"
    );
}

#[test]
fn fresh_when_artifact_mtime_equals_newest_source_mtime() {
    // 相等按新鲜处理：否则文件系统时间戳精度会让同一份产物每次运行都被判过期。
    let temp = TestDir::new("equal-mtime");
    let root = temp.path();
    write_runtime_source_tree(root, 1_700_000_000);
    let artifact = write_artifact(&root.join("target"), at(1_700_000_000));

    assert!(
        stale_runtime_staticlib_in(root, &artifact).is_none(),
        "equal mtimes must not trigger a rebuild loop"
    );
}

#[test]
fn no_staleness_without_a_runtime_source_tree() {
    // 发行版/已安装 CLI 只有二进制没有源码：无从判定，按旧行为复用产物。
    let temp = TestDir::new("no-sources");
    let root = temp.path();
    let artifact = write_artifact(&root.join("target"), at(1_000_000_000));

    assert!(
        stale_runtime_staticlib_in(root, &artifact).is_none(),
        "without a source tree freshness is unknown, not stale"
    );
}

#[test]
fn newest_source_includes_build_inputs_outside_src() {
    let temp = TestDir::new("build-inputs");
    let root = temp.path();
    write_file(
        root,
        "crates/ql-runtime/src/lib.rs",
        "pub fn qlrt_probe() {}\n",
        at(1_000),
    );
    write_file(root, "crates/ql-runtime/Cargo.toml", "[lib]\n", at(2_000));
    let build_rs = write_file(
        root,
        "crates/ql-runtime/build.rs",
        "fn main() {}\n",
        at(3_000),
    );

    let (modified, path) =
        newest_runtime_source(root).expect("a runtime crate directory must yield build inputs");

    assert_eq!(
        modified,
        at(3_000),
        "build.rs is part of the staticlib inputs"
    );
    assert_eq!(path, build_rs);
}

#[test]
fn runtime_staticlib_candidates_prefer_target_specific_release_layout() {
    let target_dir = Path::new("C:/qlang/target");
    let target = RuntimeTarget {
        triple: Some("x86_64-pc-windows-gnu"),
        bare: false,
    };

    let candidates = runtime_staticlib_candidates(target_dir, &target);

    assert_eq!(candidates.len(), 4);
    assert_eq!(
        candidates[0],
        target_dir
            .join("x86_64-pc-windows-gnu")
            .join("release")
            .join(RUNTIME_STATICLIB_FILE_NAME)
    );
    assert_eq!(
        candidates[3],
        target_dir.join("debug").join(RUNTIME_STATICLIB_FILE_NAME)
    );
}

#[test]
fn bare_target_uses_cross_triple_without_host_fallbacks() {
    let target_dir = Path::new("C:/qlang/target");
    let target = RuntimeTarget::for_platform(Platform::thumbv7m());
    assert!(target.bare);
    assert_eq!(target.triple, Some("thumbv7m-none-eabi"));
    assert_eq!(
        target.cargo_args(),
        &["--no-default-features", "--features", "bare"]
    );

    let candidates = runtime_staticlib_candidates(target_dir, &target);

    // 裸机只认交叉 target 的两个 profile 目录；宿主 target/release 里的静态库是
    // x86_64 对象，绝不能被当成候选。
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        candidates[0],
        target_dir
            .join("thumbv7m-none-eabi")
            .join("release")
            .join(RUNTIME_STATICLIB_FILE_NAME)
    );
    assert_eq!(
        candidates[1],
        target_dir
            .join("thumbv7m-none-eabi")
            .join("debug")
            .join(RUNTIME_STATICLIB_FILE_NAME)
    );
}

#[test]
fn host_target_keeps_default_triple_layout() {
    let target = RuntimeTarget::for_platform(Platform::host());
    assert!(!target.bare);
    assert!(target.cargo_args().is_empty());
}
#[test]
fn bare_runtime_capabilities_are_limited_to_fiber_tasks_and_mmio() {
    use super::is_bare_runtime_capability;

    assert!(is_bare_runtime_capability(
        RuntimeCapability::FiberTaskSpawn
    ));
    assert!(is_bare_runtime_capability(
        RuntimeCapability::FiberTaskScope
    ));
    // MMIO 的 volatile 访问只用 core::ptr，bare 后端也导出这 6 个符号（S5.3-MMIO）。
    assert!(is_bare_runtime_capability(RuntimeCapability::Mmio));
    for capability in [
        RuntimeCapability::FiberChan,
        RuntimeCapability::FiberAtomic,
        RuntimeCapability::FiberThread,
        RuntimeCapability::FiberIo,
    ] {
        assert!(
            !is_bare_runtime_capability(capability),
            "{capability:?} only exists in the hosted runtime"
        );
    }
}

#[test]
fn bare_link_rejects_host_only_capabilities_before_linking() {
    let error = resolve_runtime_link_inputs(
        Platform::thumbv7m(),
        &[RuntimeCapability::FiberChan],
        RuntimeLinkStage::Link,
    )
    .expect_err("the bare runtime has no chan ABI");

    // 诊断必须可操作：点名缺的能力、目标三元组与支持的 ABI 子集，而不是把用户丢给
    // 一屏 `undefined symbol: qlrt_chan_*`。
    assert!(error.contains("fiber-chan"), "{error}");
    assert!(error.contains("thumbv7m-none-eabi"), "{error}");
    assert!(error.contains("fiber-task-scope"), "{error}");
}
