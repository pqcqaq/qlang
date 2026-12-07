//! `runtime_link` 新鲜度判定的单元测试。
//!
//! 大部分测试用临时目录手工造 `<root>/crates/ql-runtime` 源码树和 target 产物，
//! 再用 `FileTimes` 精确设置 mtime，钉住“产物旧于源码 = 过期”的边界（mtime
//! 相等算新鲜，源码树缺失算未知/复用）。
//!
//! `cargo_fresh_build_does_not_prove_sources_are_unrelated` 例外：它会真的起一次
//! cargo，用最小 fixture 复刻“cfg 门控源码比产物新、但不在宿主构建输入里”的现场
//! （task-198 的根因：初筛把这类文件当成过期证据，cargo 却判定 Fresh，于是每次
//! 都“重建”却从不重编，最终报“自动重建后仍然过期”）。
//!
//! 真正的重建行为由 `crates/ql-cli/tests/runtime_link_freshness.rs` 端到端覆盖。

use std::fs::{self, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ql_driver::{Platform, RuntimeLinkStage};

use ql_runtime::RuntimeCapability;

use super::{
    RUNTIME_STATICLIB_FILE_NAME, RuntimeBuildOutcome, RuntimeTarget, StaleRuntimeStaticlib,
    accept_runtime_staticlib_after_build, build_runtime_staticlib,
    cargo_confirmed_fresh_runtime_staticlib, newest_runtime_source,
    remember_cargo_confirmed_fresh_runtime_staticlib, resolve_runtime_link_inputs,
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
    let temp = TestDir::new("candidate-prefs");
    let target_dir = temp.path();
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
    let temp = TestDir::new("bare-candidates");
    let target_dir = temp.path();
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

/// 一次构建的结论：cargo 判 Fresh（没重编）时复用产物，不报错。
///
/// 这是 task-198 修复的核心：初筛命中的“较新文件”可能只是 cfg 门控模块，cargo
/// 没重编就证明它不属于本次构建输入，此时必须复用而不是报“自动重建后仍过期”。
#[test]
fn fresh_cargo_build_reuses_artifact_instead_of_failing() {
    let temp = TestDir::new("cargo-fresh");
    let artifact = temp.path().join(RUNTIME_STATICLIB_FILE_NAME);
    fs::write(&artifact, b"!<arch>\n").expect("write fake runtime staticlib");
    let outcome = RuntimeBuildOutcome {
        staticlib: artifact.clone(),
        cargo_recompiled: false,
    };
    let stale = StaleRuntimeStaticlib {
        staticlib: artifact.clone(),
        newest_source: PathBuf::from("crates/ql-runtime/src/fiber/bare/sched.rs"),
    };

    let accepted = accept_runtime_staticlib_after_build(&outcome, Some(stale))
        .expect("cargo skipping recompilation must not surface as a stale-artifact error");
    assert_eq!(accepted, artifact);
}

/// cargo 真重编且产物已不旧：正常接受。
#[test]
fn recompiled_artifact_that_is_fresh_is_accepted() {
    let temp = TestDir::new("cargo-recompiled-fresh");
    let artifact = temp.path().join(RUNTIME_STATICLIB_FILE_NAME);
    fs::write(&artifact, b"!<arch>\n").expect("write fake runtime staticlib");
    let outcome = RuntimeBuildOutcome {
        staticlib: artifact.clone(),
        cargo_recompiled: true,
    };

    let accepted = accept_runtime_staticlib_after_build(&outcome, None)
        .expect("a recompiled artifact whose mtime caught up is usable");
    assert_eq!(accepted, artifact);
}

/// cargo 重编了、产物却仍旧比源码旧：这是真异常（写入被拦截/产物被覆盖等），
/// 必须给出可操作错误，不能静默复用一份时间戳可疑的产物。
#[test]
fn recompiled_but_still_stale_artifact_is_an_actionable_error() {
    let temp = TestDir::new("cargo-recompiled-stale");
    let artifact = temp.path().join(RUNTIME_STATICLIB_FILE_NAME);
    fs::write(&artifact, b"!<arch>\n").expect("write fake runtime staticlib");
    let outcome = RuntimeBuildOutcome {
        staticlib: artifact.clone(),
        cargo_recompiled: true,
    };
    let newest_source = PathBuf::from("crates/ql-runtime/src/fiber/task.rs");
    let stale = StaleRuntimeStaticlib {
        staticlib: artifact,
        newest_source: newest_source.clone(),
    };

    let error = accept_runtime_staticlib_after_build(&outcome, Some(stale))
        .expect_err("a rebuild that leaves the artifact older than sources must fail loudly");
    assert!(error.contains("自动重建后"), "{error}");
    assert!(
        error.contains(&newest_source.display().to_string()),
        "{error}"
    );
    assert!(error.contains("请删除该产物后重试"), "{error}");
    assert!(error.contains("QLANG_RUNTIME_STATICLIB"), "{error}");
}

/// 进程内确认缓存以产物 mtime 为键：产物被重建（mtime 变化）后必须重新问 cargo。
#[test]
fn cargo_confirmation_cache_expires_when_artifact_mtime_changes() {
    let temp = TestDir::new("cargo-confirmed-cache");
    let artifact = temp.path().join(RUNTIME_STATICLIB_FILE_NAME);
    fs::write(&artifact, b"!<arch>\n").expect("write fake runtime staticlib");
    set_modified(&artifact, at(1_000_000_000));

    assert!(!cargo_confirmed_fresh_runtime_staticlib(&artifact));
    remember_cargo_confirmed_fresh_runtime_staticlib(&artifact);
    assert!(
        cargo_confirmed_fresh_runtime_staticlib(&artifact),
        "a remembered artifact must skip repeated cargo runs in the same process"
    );

    // 产物换了时间戳 = 被重建过，旧的“cargo 确认过”不再可信。
    set_modified(&artifact, at(2_000_000_000));
    assert!(!cargo_confirmed_fresh_runtime_staticlib(&artifact));
}

/// 最小 cargo fixture：`gated_part` 只在 `bare` feature 下编译，宿主构建不需要它。
fn write_cargo_fixture(root: &Path) {
    write_file(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/ql-runtime\"]\nresolver = \"2\"\n",
        SystemTime::now(),
    );
    write_file(
        root,
        "crates/ql-runtime/Cargo.toml",
        "[package]\nname = \"ql-runtime\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [lib]\ncrate-type = [\"rlib\", \"staticlib\"]\n\n[features]\nbare = []\n",
        SystemTime::now(),
    );
    write_file(
        root,
        "crates/ql-runtime/src/lib.rs",
        "mod hosted_part;\n\n// 只有 bare 构建才编译；宿主 release 静态库不需要它，\n\
         // 和真实 ql-runtime 的 foundation/fiber::bare 完全同构。\n\
         #[cfg(feature = \"bare\")]\nmod gated_part;\n\n\
         pub fn qlrt_probe() -> u32 {\n    hosted_part::hosted_probe()\n}\n",
        SystemTime::now(),
    );
    write_file(
        root,
        "crates/ql-runtime/src/hosted_part.rs",
        "pub fn hosted_probe() -> u32 {\n    1\n}\n",
        SystemTime::now(),
    );
    write_file(
        root,
        "crates/ql-runtime/src/gated_part.rs",
        "#[allow(dead_code)]\npub fn gated_probe() -> u32 {\n    2\n}\n",
        SystemTime::now(),
    );
}

/// 真实 cargo 复现 task-198 的现场：门控源码 mtime 比产物新，cargo 却判 Fresh。
///
/// 关键断言不是“cargo 会 Fresh”（那是已知事实），而是“初筛让它变新 + cargo 没重编”
/// 这个组合下 `accept_runtime_staticlib_after_build` 必须接受产物。修复前这条路径
/// 直接报“自动重建后仍然过期”，`ql test stdlib` 29 个测试全挂。
#[test]
fn cargo_fresh_build_does_not_prove_sources_are_unrelated() {
    let temp = TestDir::new("cargo-fixture");
    let root = temp.path();
    write_cargo_fixture(root);
    let target_dir = root.join("target");
    let target = RuntimeTarget::current();
    let ability = "fiber-task-spawn";

    let first = match build_runtime_staticlib(root, &target_dir, &target, ability) {
        Ok(outcome) => outcome,
        Err(error) if error.contains("无法启动") => {
            // 没有可用 cargo 的环境（例如只装了预编译 CLI）跳过，而不是误报失败。
            eprintln!("skip: cargo unavailable: {error}");
            return;
        }
        Err(error) => panic!("fixture build should succeed: {error}"),
    };
    assert!(
        first.cargo_recompiled,
        "the first build writes the artifact, so it counts as a recompile"
    );
    assert!(first.staticlib.is_file(), "{}", first.staticlib.display());
    let artifact_mtime = fs::metadata(&first.staticlib)
        .and_then(|metadata| metadata.modified())
        .expect("built artifact has an mtime");

    // 制造现场：只碰 cfg 门控源码（mtime 远未来）。初筛一定会说“过期”。
    let gated = root.join("crates/ql-runtime/src/gated_part.rs");
    set_modified(&gated, SystemTime::now() + Duration::from_secs(3600));
    let stale = stale_runtime_staticlib_in(root, &first.staticlib)
        .expect("the gated source is newer than the artifact, so the cheap screen says stale");
    assert_eq!(stale.newest_source, gated);

    let second = match build_runtime_staticlib(root, &target_dir, &target, ability) {
        Ok(outcome) => outcome,
        Err(error) => panic!("second fixture build should succeed: {error}"),
    };
    let second_mtime = fs::metadata(&second.staticlib)
        .and_then(|metadata| metadata.modified())
        .expect("artifact still has an mtime");
    assert!(
        !second.cargo_recompiled,
        "cargo must skip recompilation: the gated source is not an input of the hosted staticlib"
    );
    assert_eq!(
        second_mtime, artifact_mtime,
        "a Fresh cargo run must not touch the artifact; otherwise the mtime proxy is meaningless"
    );

    // 修复点：cargo 没重编 ⇒ 初筛结论作废，产物可用（不报“自动重建后仍然过期”）。
    let accepted = accept_runtime_staticlib_after_build(&second, Some(stale))
        .expect("Fresh cargo run must make the stale screen result irrelevant");
    assert_eq!(accepted, second.staticlib);
    // 初筛本身没变，说明下一次调用仍会先看到“过期” —— 所以进程内缓存不能少。
    assert!(
        stale_runtime_staticlib_in(root, &second.staticlib).is_some(),
        "the cheap screen keeps matching; that is why the confirmed-fresh cache exists"
    );
    remember_cargo_confirmed_fresh_runtime_staticlib(&second.staticlib);
    assert!(
        cargo_confirmed_fresh_runtime_staticlib(&second.staticlib),
        "the accepted artifact must be remembered so later test executables skip cargo"
    );

    // 反向对照：碰真正的构建输入，cargo 必须重编（否则上面的 Fresh 断言可能只是
    // cargo 一直不工作）。改内容并保持 mtime 在产物之后。
    let hosted = root.join("crates/ql-runtime/src/hosted_part.rs");
    fs::write(&hosted, "pub fn hosted_probe() -> u32 {\n    42\n}\n")
        .expect("rewrite hosted source to force recompilation");
    set_modified(&hosted, SystemTime::now() + Duration::from_secs(7200));
    let third = match build_runtime_staticlib(root, &target_dir, &target, ability) {
        Ok(outcome) => outcome,
        Err(error) => panic!("third fixture build should succeed: {error}"),
    };
    assert!(
        third.cargo_recompiled,
        "touching a real build input must make cargo recompile"
    );
}
