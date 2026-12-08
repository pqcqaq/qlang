use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::Platform;
use crate::toolchain::{
    ArchiverFlavor, ArchiverInvocation, ProgramInvocation, ToolchainError, ToolchainOptions,
};

use super::{
    BuildCHeaderOptions, BuildEmit, BuildError, BuildOptions, BuildProfile, CHeaderSurface,
    CODEGEN_TEMP_DIR_NAME, ToolchainEmissionWorkspace, build_file, create_codegen_staging_dir,
    default_build_c_header_output_path, default_output_path, emit_build_artifact, object_extension,
    prepare_build_codegen, resolve_build_outputs, run_object_backed_final_artifact,
    sweep_stale_codegen_staging_dirs,
};

fn dump_ir_for_debug(rendered: &str) {
    let Ok(dir) = std::env::var("QL_IR_DUMP") else {
        return;
    };
    let name = std::thread::current()
        .name()
        .unwrap_or("unknown")
        .replace("::", "_");
    let _ = std::fs::write(
        std::path::Path::new(&dir).join(format!("{name}.ll")),
        rendered,
    );
}
fn compact_test_prefix(prefix: &str) -> String {
    let readable = prefix
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '-')
        .take(24)
        .collect::<String>();
    let readable = readable.trim_matches('-');
    let mut hasher = DefaultHasher::new();
    prefix.hash(&mut hasher);
    let hash = hasher.finish();
    if readable.is_empty() {
        format!("t-{hash:016x}")
    } else {
        format!("{readable}-{hash:016x}")
    }
}

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let prefix = compact_test_prefix(prefix);
        let path = env::temp_dir().join(format!("{prefix}-{unique}"));
        fs::create_dir_all(&path).expect("create temporary test directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create test parent directory");
        }
        fs::write(&path, contents).expect("write test file");
        path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn default_output_path_uses_target_ql_layout() {
    let llvm_ir = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::LlvmIr,
    );
    let assembly = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::Assembly,
    );
    let object = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::Object,
    );
    let executable = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::Executable,
    );
    let dynamic_library = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::DynamicLibrary,
    );
    let static_library = default_output_path(
        Path::new("D:/workspace/demo"),
        Path::new("src/app.ql"),
        BuildProfile::Release,
        BuildEmit::StaticLibrary,
    );

    assert_eq!(
        llvm_ir,
        PathBuf::from("D:/workspace/demo/target/ql/release/app.ll")
    );
    assert_eq!(
        assembly,
        PathBuf::from("D:/workspace/demo/target/ql/release/app.s")
    );
    assert_eq!(
        object,
        PathBuf::from(format!(
            "D:/workspace/demo/target/ql/release/app.{}",
            if cfg!(windows) { "obj" } else { "o" }
        ))
    );
    assert_eq!(
        executable,
        PathBuf::from(if cfg!(windows) {
            "D:/workspace/demo/target/ql/release/app.exe"
        } else {
            "D:/workspace/demo/target/ql/release/app"
        })
    );
    assert_eq!(
        dynamic_library,
        PathBuf::from(if cfg!(windows) {
            "D:/workspace/demo/target/ql/release/app.dll"
        } else if cfg!(target_os = "macos") {
            "D:/workspace/demo/target/ql/release/libapp.dylib"
        } else {
            "D:/workspace/demo/target/ql/release/libapp.so"
        })
    );
    assert_eq!(
        static_library,
        PathBuf::from(if cfg!(windows) {
            "D:/workspace/demo/target/ql/release/app.lib"
        } else {
            "D:/workspace/demo/target/ql/release/libapp.a"
        })
    );
}

#[test]
fn default_build_c_header_output_path_uses_artifact_directory_and_source_stem() {
    let exports = default_build_c_header_output_path(
        Path::new("D:/workspace/demo/target/ql/debug/libffi_export.so"),
        Path::new("src/ffi_export.ql"),
        CHeaderSurface::Exports,
    );
    let imports = default_build_c_header_output_path(
        Path::new("D:/workspace/demo/artifacts/math.lib"),
        Path::new("pkg/math.ql"),
        CHeaderSurface::Imports,
    );
    let both = default_build_c_header_output_path(
        Path::new("D:/workspace/demo/artifacts/libsurface.a"),
        Path::new("pkg/surface.ql"),
        CHeaderSurface::Both,
    );

    assert_eq!(
        exports,
        PathBuf::from("D:/workspace/demo/target/ql/debug/ffi_export.h")
    );
    assert_eq!(
        imports,
        PathBuf::from("D:/workspace/demo/artifacts/math.imports.h")
    );
    assert_eq!(
        both,
        PathBuf::from("D:/workspace/demo/artifacts/surface.ffi.h")
    );
}

#[test]
fn build_file_writes_llvm_ir_to_explicit_output() {
    let dir = TestDir::new("ql-driver-build");
    let source = dir.write(
        "sample.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    return add_one(41)
}
"#,
    );
    let output = dir.path().join("artifacts/sample.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("build file should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("define i32 @main()"));
    assert!(rendered.contains("define i64 @ql_sample_1_main()"));
    assert!(rendered.contains("call i64 @ql_sample_0_add_one(i64 41)"));
}

#[test]
fn prepare_build_codegen_returns_analysis_ir_and_export_metadata() {
    let source = r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    return add_one(41)
}
"#;

    let prepared = prepare_build_codegen(
        Path::new("sample.ql"),
        source,
        BuildEmit::LlvmIr,
        None,
        Platform::host(),
    )
    .expect("codegen preparation should succeed for a valid program");

    assert_eq!(prepared.source, source);
    assert!(!prepared.analysis.has_errors());
    assert!(prepared.exported_symbols.is_empty());
    assert!(prepared.ir.contains("define i32 @main()"));
    assert!(
        prepared
            .ir
            .contains("call i64 @ql_sample_0_add_one(i64 41)")
    );
}

#[test]
fn prepare_build_codegen_requires_dynamic_library_exports() {
    let source = r#"
fn helper() -> Int {
    return 1
}
"#;

    let error = prepare_build_codegen(
        Path::new("library.ql"),
        source,
        BuildEmit::DynamicLibrary,
        None,
        Platform::host(),
    )
    .expect_err("dylib codegen preparation should require a public extern export");

    match error {
        BuildError::InvalidInput(message) => assert!(
            message.contains("requires at least one public top-level"),
            "unexpected invalid input message: {message}"
        ),
        other => panic!("expected invalid input error, got {other:?}"),
    }
}

#[test]
fn resolve_build_outputs_tracks_artifact_header_and_link_input_locks() {
    let dir = TestDir::new("ql-driver-build-output-resolution");
    let output = dir.path().join("artifacts/ffi_export.dll");
    let link_input = dir.path().join("deps/helper.lib");

    let resolved = resolve_build_outputs(
        Path::new("src/ffi_export.ql"),
        &BuildOptions {
            emit: BuildEmit::DynamicLibrary,
            profile: BuildProfile::Release,
            output: Some(output.clone()),
            c_header: Some(BuildCHeaderOptions {
                output: None,
                surface: CHeaderSurface::Exports,
            }),
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
        &[link_input.clone()],
    )
    .expect("build output resolution should succeed");

    let header_path = output
        .parent()
        .expect("explicit output should have a parent")
        .join("ffi_export.h");
    assert_eq!(resolved.output_path, output);
    assert_eq!(
        resolved
            .c_header_options
            .as_ref()
            .and_then(|options| options.output.as_ref()),
        Some(&header_path)
    );
    assert_eq!(
        resolved.locked_paths,
        vec![resolved.output_path.clone(), link_input, header_path]
    );
}

#[test]
fn resolve_build_outputs_rejects_header_output_path_collisions() {
    let dir = TestDir::new("ql-driver-build-output-collision");
    let output = dir.path().join("artifacts/ffi_export.dll");

    let error = resolve_build_outputs(
        Path::new("src/ffi_export.ql"),
        &BuildOptions {
            emit: BuildEmit::DynamicLibrary,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: Some(BuildCHeaderOptions {
                output: Some(output),
                surface: CHeaderSurface::Exports,
            }),
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
        &[],
    )
    .expect_err("header output path collisions should be rejected before emission");

    match error {
        BuildError::InvalidInput(message) => assert!(
            message.contains("must differ from the primary artifact output"),
            "unexpected invalid input message: {message}"
        ),
        other => panic!("expected invalid input error, got {other:?}"),
    }
}

#[test]
fn toolchain_emission_workspace_tracks_intermediate_and_cleanup_paths() {
    let dir = TestDir::new("ql-driver-emission-workspace");
    let output = dir.path().join("artifacts/module.bin");
    let output_dir = output.parent().expect("output should have a parent");

    let assembly_workspace =
        ToolchainEmissionWorkspace::without_object(&output).expect("create assembly workspace");
    let staging_root = output_dir.join(CODEGEN_TEMP_DIR_NAME);
    assert!(
        staging_root.is_dir(),
        "staging root should be created next to the output"
    );
    assert_eq!(
        assembly_workspace.intermediate_dir().parent(),
        Some(staging_root.as_path())
    );
    assert!(
        assembly_workspace.intermediate_dir().is_dir(),
        "per-build staging directory should exist"
    );
    assert_eq!(
        assembly_workspace.intermediate_ir.parent(),
        Some(assembly_workspace.intermediate_dir())
    );
    assert!(assembly_workspace.intermediate_object.is_none());
    assert!(
        assembly_workspace
            .intermediate_ir
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen.ll"))
    );
    assert_eq!(
        assembly_workspace.preserved_ir(),
        vec![assembly_workspace.intermediate_ir.clone()]
    );
    assert_eq!(
        assembly_workspace.cleanup_after_success(),
        vec![assembly_workspace.temp_output_path.clone()]
    );

    let link_workspace =
        ToolchainEmissionWorkspace::with_object(&output).expect("create link workspace");
    let intermediate_object = link_workspace.intermediate_object();
    assert_eq!(
        intermediate_object.parent(),
        Some(link_workspace.intermediate_dir())
    );
    assert_eq!(
        intermediate_object
            .extension()
            .and_then(|extension| extension.to_str()),
        Some(object_extension())
    );
    assert_eq!(
        link_workspace.preserved_ir_and_object(),
        vec![
            link_workspace.intermediate_ir.clone(),
            intermediate_object.clone()
        ]
    );
    assert_eq!(
        link_workspace.cleanup_after_success(),
        vec![
            intermediate_object.clone(),
            link_workspace.temp_output_path.clone()
        ]
    );
    assert_eq!(
        link_workspace
            .temp_output_path
            .extension()
            .and_then(|extension| extension.to_str()),
        Some("bin")
    );
}

#[test]
fn codegen_staging_directories_are_unique_and_nested_under_tmp() {
    let dir = TestDir::new("ql-driver-codegen-staging-unique");
    let output = dir.path().join("artifacts/module.bin");
    let output_dir = output.parent().expect("output should have a parent");

    let first = create_codegen_staging_dir(&output).expect("create first staging directory");
    let second = create_codegen_staging_dir(&output).expect("create second staging directory");

    assert_ne!(first, second, "every build should get its own staging dir");
    assert_eq!(
        first.parent(),
        Some(output_dir.join(CODEGEN_TEMP_DIR_NAME).as_path())
    );
    assert_eq!(
        second.parent(),
        Some(output_dir.join(CODEGEN_TEMP_DIR_NAME).as_path())
    );
    let pid_prefix = format!("{}.", std::process::id());
    for staging in [&first, &second] {
        let name = staging
            .file_name()
            .and_then(|name| name.to_str())
            .expect("staging directory should have a utf-8 name");
        assert!(
            name.starts_with(&pid_prefix),
            "staging directory should be namespaced by the current pid: {name}"
        );
        assert!(staging.is_dir());
    }
}

#[test]
fn emit_build_artifact_writes_llvm_ir_directly() {
    let dir = TestDir::new("ql-driver-emission-llvm-ir");
    let output = dir.path().join("artifacts/direct.ll");
    fs::create_dir_all(output.parent().expect("output should have a parent"))
        .expect("create output directory");

    let retained_intermediate_dir = emit_build_artifact(
        BuildEmit::LlvmIr,
        &output,
        "define i32 @main() { ret i32 0 }\n",
        &[],
        &[],
        &ToolchainOptions {
            clang: Some(ProgramInvocation::new("missing-clang-should-not-run")),
            ..ToolchainOptions::default()
        },
        false,
    )
    .expect("LLVM IR emission should not require toolchain discovery");

    assert!(
        retained_intermediate_dir.is_none(),
        "--emit llvm-ir has no intermediate artifacts to retain"
    );
    assert_eq!(
        fs::read_to_string(&output).expect("read emitted LLVM IR"),
        "define i32 @main() { ret i32 0 }\n"
    );
}

#[test]
fn toolchain_emission_workspace_promotes_output_and_removes_intermediates() {
    let dir = TestDir::new("ql-driver-emission-promote-cleanup");
    let output = dir.path().join("artifacts/module.bin");
    fs::create_dir_all(output.parent().expect("output should have a parent"))
        .expect("create output directory");
    let workspace =
        ToolchainEmissionWorkspace::with_object(&output).expect("create emission workspace");
    fs::write(&workspace.intermediate_ir, "preserved-ir").expect("write intermediate IR");
    fs::write(workspace.intermediate_object(), "preserved-object")
        .expect("write intermediate object");
    fs::write(&workspace.temp_output_path, "fresh-output").expect("write temp output");

    let retained = workspace
        .promote_to_output(&output, false)
        .expect("promotion should replace final output");

    assert!(retained.is_none(), "default build should not keep codegen");
    assert_eq!(
        fs::read_to_string(&output).expect("read promoted output"),
        "fresh-output"
    );
    assert!(
        !workspace.intermediate_dir().exists(),
        "default promotion should remove the whole codegen staging directory"
    );
}

#[test]
fn toolchain_emission_workspace_keep_codegen_retains_staging_directory() {
    let dir = TestDir::new("ql-driver-emission-promote-keep");
    let output = dir.path().join("artifacts/module.bin");
    fs::create_dir_all(output.parent().expect("output should have a parent"))
        .expect("create output directory");
    let workspace =
        ToolchainEmissionWorkspace::with_object(&output).expect("create emission workspace");
    fs::write(&workspace.intermediate_ir, "preserved-ir").expect("write intermediate IR");
    fs::write(workspace.intermediate_object(), "preserved-object")
        .expect("write intermediate object");
    fs::write(&workspace.temp_output_path, "fresh-output").expect("write temp output");

    let retained = workspace
        .promote_to_output(&output, true)
        .expect("promotion should replace final output");

    assert_eq!(
        retained.as_deref(),
        Some(workspace.intermediate_dir()),
        "--keep-codegen should report the retained staging directory"
    );
    assert_eq!(
        fs::read_to_string(&output).expect("read promoted output"),
        "fresh-output"
    );
    assert!(workspace.intermediate_dir().is_dir());
    assert_eq!(
        fs::read_to_string(&workspace.intermediate_ir).expect("read retained IR"),
        "preserved-ir"
    );
    assert!(
        !workspace.intermediate_object().exists(),
        "object file is still consumed by the linker/archiver even with --keep-codegen"
    );
    assert!(!workspace.temp_output_path.exists());
}

/// 输出目录顶层的 `*.codegen.*` 残留（成功构建里必须为空）。
fn top_level_codegen_entries(output_dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(output_dir)
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect()
}

/// `.tmp` 下所有 codegen 产物（失败/保留时应有 `.codegen.*`）。
fn staging_codegen_entries(output_dir: &Path) -> Vec<PathBuf> {
    let staging_root = output_dir.join(CODEGEN_TEMP_DIR_NAME);
    let mut entries = Vec::new();
    let Ok(staging_dirs) = fs::read_dir(&staging_root) else {
        return entries;
    };
    for staging in staging_dirs.filter_map(Result::ok) {
        let Ok(files) = fs::read_dir(staging.path()) else {
            continue;
        };
        entries.extend(files.filter_map(Result::ok).map(|file| file.path()));
    }
    entries
}

#[test]
fn successful_build_leaves_no_codegen_artifacts_behind() {
    let dir = TestDir::new("ql-driver-codegen-success-cleanup");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 42
}
"#,
    );
    let output = dir.path().join(format!(
        "artifacts/sample.{}",
        if cfg!(windows) { "obj" } else { "o" }
    ));
    let clang = mock_success_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("object build should succeed");

    assert!(artifact.retained_intermediate_dir.is_none());
    let output_dir = output.parent().expect("object output should have a parent");
    assert_eq!(
        top_level_codegen_entries(output_dir),
        Vec::<PathBuf>::new(),
        "successful builds must not leave *.codegen.* next to the output"
    );
    let staging_root = output_dir.join(CODEGEN_TEMP_DIR_NAME);
    assert!(
        !staging_root.exists()
            || fs::read_dir(&staging_root)
                .expect("read staging root")
                .next()
                .is_none(),
        "successful builds should remove their staging directory"
    );
}

#[test]
fn failed_build_keeps_intermediates_in_tmp_staging_directory() {
    let dir = TestDir::new("ql-driver-codegen-failure-preserve");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 42
}
"#,
    );
    let output = dir.path().join(format!(
        "artifacts/sample.{}",
        if cfg!(windows) { "obj" } else { "o" }
    ));
    let clang = mock_failure_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("build should fail");
    let preserved = error
        .preserved_artifacts()
        .expect("toolchain failure should preserve intermediates");
    assert_eq!(preserved.len(), 1, "expected exactly one preserved IR");

    let intermediate_ir = &preserved[0];
    assert!(
        intermediate_ir.is_file(),
        "preserved IR should exist at {}",
        intermediate_ir.display()
    );
    let staging_dir = intermediate_ir
        .parent()
        .expect("preserved IR should live in a staging directory");
    assert_eq!(
        staging_dir.parent(),
        Some(
            output
                .parent()
                .unwrap()
                .join(CODEGEN_TEMP_DIR_NAME)
                .as_path()
        ),
        "failed build artifacts should live under <output_dir>/.tmp/<pid>.<nanos>/"
    );
    assert!(staging_dir.is_dir());
    let staging_name = staging_dir
        .file_name()
        .and_then(|name| name.to_str())
        .expect("staging directory should have a utf-8 name");
    assert!(
        staging_name.starts_with(&format!("{}.", std::process::id())),
        "staging directory should be namespaced by the current pid: {staging_name}"
    );
    assert_eq!(
        top_level_codegen_entries(output.parent().unwrap()),
        Vec::<PathBuf>::new(),
        "failed builds must not leak *.codegen.* next to the output"
    );
    assert!(
        staging_codegen_entries(output.parent().unwrap())
            .iter()
            .any(|path| path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen.ll"))),
        "failed build should keep the IR inside the .tmp staging directory"
    );
}

#[test]
fn keep_codegen_retains_intermediates_after_success() {
    let dir = TestDir::new("ql-driver-codegen-keep");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 42
}
"#,
    );
    let output = dir.path().join(format!(
        "artifacts/sample.{}",
        if cfg!(windows) { "obj" } else { "o" }
    ));
    let clang = mock_success_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: true,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("object build should succeed");
    let retained = artifact
        .retained_intermediate_dir
        .expect("--keep-codegen should report a retained directory");

    assert!(retained.is_dir());
    assert_eq!(
        retained.parent(),
        Some(
            output
                .parent()
                .unwrap()
                .join(CODEGEN_TEMP_DIR_NAME)
                .as_path()
        )
    );
    let kept_ir = fs::read_dir(&retained)
        .expect("read retained staging directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen.ll"))
        })
        .expect("retained directory should still contain the codegen IR");
    assert!(kept_ir.is_file());
    assert_eq!(
        fs::read_to_string(&artifact.path).expect("read generated object placeholder"),
        "mock-object"
    );
}

#[test]
fn sweep_removes_only_stale_codegen_staging_directories() {
    let dir = TestDir::new("ql-driver-codegen-sweep");
    let staging_root = dir.path().join(CODEGEN_TEMP_DIR_NAME);
    fs::create_dir_all(&staging_root).expect("create staging root");

    // 一个已经退出的进程留下的目录。
    let dead_pid = {
        let mut command = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" });
        if cfg!(windows) {
            command.args(["/C", "exit 0"]);
        }
        let mut child = command.spawn().expect("spawn short-lived helper process");
        let pid = child.id();
        child.wait().expect("wait for helper process");
        pid
    };
    let dead_staging = staging_root.join(format!("{dead_pid}.100"));
    fs::create_dir_all(&dead_staging).expect("create dead staging directory");
    fs::write(dead_staging.join("sample.codegen.ll"), "dead").expect("write dead IR");

    // 一个不能解析成 pid 的目录与一个普通文件：都不应被清扫。
    let unrelated_dir = staging_root.join("scratch");
    fs::create_dir_all(&unrelated_dir).expect("create unrelated directory");
    fs::write(unrelated_dir.join("keep.txt"), "keep").expect("write unrelated file");
    let stray_file = staging_root.join("notes.txt");
    fs::write(&stray_file, "notes").expect("write stray file");

    // ZERO 阈值顺带覆盖「本进程的陈旧目录」回收分支（生产代码用 60s）。
    sweep_stale_codegen_staging_dirs(&staging_root, std::time::Duration::ZERO);

    assert!(
        !dead_staging.exists(),
        "staging directory of an exited process should be swept"
    );
    assert!(unrelated_dir.is_dir(), "non-pid entries must be kept");
    assert!(stray_file.is_file(), "files must be kept");
}

#[test]
fn build_file_writes_object_with_mock_toolchain() {
    let dir = TestDir::new("ql-driver-object");
    let source = dir.write(
        "sample.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    return add_one(41)
}
"#,
    );
    let output = dir.path().join(format!(
        "artifacts/sample.{}",
        if cfg!(windows) { "obj" } else { "o" }
    ));
    let clang = mock_success_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("object build should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated object placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-object");
    let leftovers = fs::read_dir(output.parent().expect("object output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen.ll"))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful object emission should clean up intermediate LLVM IR"
    );
}

#[test]
fn build_file_writes_assembly_with_mock_toolchain() {
    let dir = TestDir::new("ql-driver-asm");
    let source = dir.write(
        "sample.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    return add_one(41)
}
"#,
    );
    let output = dir.path().join("artifacts/sample.s");
    let clang = mock_success_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Assembly,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("assembly build should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated assembly placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-assembly");
    let leftovers = fs::read_dir(
        output
            .parent()
            .expect("assembly output should have a parent"),
    )
    .expect("read output directory")
    .filter_map(Result::ok)
    .map(|entry| entry.path())
    .filter(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen.ll"))
    })
    .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful assembly emission should clean up intermediate LLVM IR"
    );
}

#[test]
fn build_file_writes_executable_with_mock_toolchain() {
    let dir = TestDir::new("ql-driver-exe");
    let source = dir.write(
        "sample.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    return add_one(41)
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/sample.exe"
    } else {
        "artifacts/sample"
    });
    let clang = mock_success_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Executable,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("executable build should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated executable placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-executable");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful executable emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_writes_dynamic_library_with_extern_c_definition_exports() {
    let dir = TestDir::new("ql-driver-dylib-extern-export");
    let source = dir.write(
        "ffi_export.ql",
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_export.dll"
    } else if cfg!(target_os = "macos") {
        "artifacts/libffi_export.dylib"
    } else {
        "artifacts/libffi_export.so"
    });
    let options = BuildOptions {
        emit: BuildEmit::DynamicLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_dynamic_library_invocation(&dir, &["q_add"])),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("dynamic library build with extern definition export should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated dynamic library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-dylib");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful dynamic library emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_writes_dynamic_library_with_default_export_header_sidecar() {
    let dir = TestDir::new("ql-driver-dylib-header-sidecar");
    let source = dir.write(
        "ffi_export.ql",
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_export.dll"
    } else if cfg!(target_os = "macos") {
        "artifacts/libffi_export.dylib"
    } else {
        "artifacts/libffi_export.so"
    });
    let options = BuildOptions {
        emit: BuildEmit::DynamicLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: Some(BuildCHeaderOptions::default()),
        toolchain: ToolchainOptions {
            clang: Some(mock_dynamic_library_invocation(&dir, &["q_add"])),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("dynamic library build with header should work");
    let header = artifact
        .c_header
        .expect("dynamic library build should return a generated header");
    let rendered = fs::read_to_string(&header.path).expect("read generated sidecar header");

    assert_eq!(artifact.path, output);
    assert_eq!(header.path, dir.path().join("artifacts/ffi_export.h"));
    assert_eq!(header.surface, CHeaderSurface::Exports);
    assert_eq!(header.exported_functions, 1);
    assert_eq!(header.imported_functions, 0);
    assert!(rendered.contains("#ifndef QLANG_FFI_EXPORT_H"));
    assert!(rendered.contains("int64_t q_add(int64_t left, int64_t right);"));
}

#[test]
fn build_file_writes_static_library_without_requiring_main() {
    let dir = TestDir::new("ql-driver-staticlib");
    let source = dir.write(
        "math.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn add_two(value: Int) -> Int {
    return add_one(add_one(value))
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/math.lib"
    } else {
        "artifacts/libmath.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("static library build should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-staticlib");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful static library emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_replaces_existing_static_library_before_archiving() {
    let dir = TestDir::new("ql-driver-staticlib-replace");
    let source = dir.write(
        "math.ql",
        r#"
fn answer() -> Int {
    return 42
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/math.lib"
    } else {
        "artifacts/libmath.a"
    });
    dir.write(
        if cfg!(windows) {
            "artifacts/math.lib"
        } else {
            "artifacts/libmath.a"
        },
        "stale",
    );
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_append_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("static library rebuild should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "fresh-staticlib");
}

#[test]
fn build_file_writes_static_library_with_extern_c_calls() {
    let dir = TestDir::new("ql-driver-staticlib-extern");
    let source = dir.write(
        "ffi_math.ql",
        r#"
extern "c" {
    fn q_add(left: Int, right: Int) -> Int
}

fn add_two(value: Int) -> Int {
    return q_add(value, 2)
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_math.lib"
    } else {
        "artifacts/libffi_math.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("static library build with extern should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-staticlib");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful extern-backed static library emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_writes_static_library_with_import_header_sidecar() {
    let dir = TestDir::new("ql-driver-staticlib-import-header");
    let source = dir.write(
        "ffi_math.ql",
        r#"
extern "c" {
    fn q_add(left: Int, right: Int) -> Int
}

fn add_two(value: Int) -> Int {
    return q_add(value, 2)
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_math.lib"
    } else {
        "artifacts/libffi_math.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: Some(BuildCHeaderOptions {
            output: None,
            surface: CHeaderSurface::Imports,
        }),
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect("static library build with import header");
    let header = artifact
        .c_header
        .expect("static library build should return a generated header");
    let rendered = fs::read_to_string(&header.path).expect("read generated import header");

    assert_eq!(artifact.path, output);
    assert_eq!(header.path, dir.path().join("artifacts/ffi_math.imports.h"));
    assert_eq!(header.surface, CHeaderSurface::Imports);
    assert_eq!(header.exported_functions, 0);
    assert_eq!(header.imported_functions, 1);
    assert!(rendered.contains("#ifndef QLANG_FFI_MATH_IMPORTS_H"));
    assert!(rendered.contains("int64_t q_add(int64_t left, int64_t right);"));
}

#[test]
fn build_file_writes_static_library_with_top_level_extern_c_calls() {
    let dir = TestDir::new("ql-driver-staticlib-top-level-extern");
    let source = dir.write(
        "ffi_math_top_level.ql",
        r#"
extern "c" fn q_add(left: Int, right: Int) -> Int

fn add_two(value: Int) -> Int {
    return q_add(value, 2)
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_math_top_level.lib"
    } else {
        "artifacts/libffi_math_top_level.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("static library build with top-level extern should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-staticlib");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful top-level extern-backed static library emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_writes_static_library_with_extern_c_definition_exports() {
    let dir = TestDir::new("ql-driver-staticlib-extern-export");
    let source = dir.write(
        "ffi_export.ql",
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_export.lib"
    } else {
        "artifacts/libffi_export.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("static library build with extern definition export should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-staticlib");
    let leftovers = fs::read_dir(output.parent().expect("output should have a parent"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
        })
        .collect::<Vec<_>>();
    assert!(
        leftovers.is_empty(),
        "successful extern definition export static library emission should clean up intermediate artifacts"
    );
}

#[test]
fn build_file_preserves_intermediate_ir_on_toolchain_failure() {
    let dir = TestDir::new("ql-driver-toolchain-fail");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );
    let output = dir.path().join(format!(
        "artifacts/fail.{}",
        if cfg!(windows) { "obj" } else { "o" }
    ));
    let clang = mock_failure_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("object build should fail");
    let intermediate = error
        .intermediate_ir()
        .expect("toolchain failures should keep intermediate IR")
        .to_path_buf();

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert!(
        intermediate.exists(),
        "intermediate LLVM IR should be preserved"
    );
    let rendered = fs::read_to_string(intermediate).expect("read preserved LLVM IR");
    assert!(rendered.contains("define i64 @ql_sample_0_main()"));
}

#[test]
fn build_file_preserves_existing_object_on_toolchain_failure() {
    let dir = TestDir::new("ql-driver-object-fail-preserve-existing");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );
    let output_relative = if cfg!(windows) {
        "artifacts/stale.obj"
    } else {
        "artifacts/stale.o"
    };
    let output = dir.path().join(output_relative);
    dir.write(output_relative, "old-object");
    let options = BuildOptions {
        emit: BuildEmit::Object,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_failure_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("object build should fail");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(
        fs::read_to_string(&output).expect("read preserved object artifact"),
        "old-object"
    );
}

#[test]
fn build_file_preserves_ir_and_object_on_link_failure() {
    let dir = TestDir::new("ql-driver-link-fail");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/fail.exe"
    } else {
        "artifacts/fail"
    });
    let clang = mock_link_failure_invocation(&dir);
    let options = BuildOptions {
        emit: BuildEmit::Executable,
        profile: BuildProfile::Debug,
        output: Some(output),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(clang),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("executable build should fail");
    let preserved = error
        .preserved_artifacts()
        .expect("link failure should preserve intermediates");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(preserved.len(), 2);
    assert!(preserved.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen.ll"))
    }));
    assert!(preserved.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen."))
            && path.extension().and_then(|ext| ext.to_str())
                == Some(if cfg!(windows) { "obj" } else { "o" })
    }));
}

#[test]
fn build_file_preserves_existing_executable_on_link_failure() {
    let dir = TestDir::new("ql-driver-link-fail-preserve-existing");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );
    let output_relative = if cfg!(windows) {
        "artifacts/stale.exe"
    } else {
        "artifacts/stale"
    };
    let output = dir.path().join(output_relative);
    dir.write(output_relative, "old-executable");
    let options = BuildOptions {
        emit: BuildEmit::Executable,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_link_failure_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("executable build should fail");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(
        fs::read_to_string(&output).expect("read preserved executable artifact"),
        "old-executable"
    );
}

#[test]
fn build_file_preserves_ir_and_object_on_archive_failure() {
    let dir = TestDir::new("ql-driver-archive-fail");
    let source = dir.write(
        "math.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/math.lib"
    } else {
        "artifacts/libmath.a"
    });
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_archive_failure_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("static library build should fail");
    let preserved = error
        .preserved_artifacts()
        .expect("archive failure should preserve intermediates");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(preserved.len(), 2);
    assert!(preserved.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen.ll"))
    }));
    assert!(preserved.iter().any(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen."))
            && path.extension().and_then(|ext| ext.to_str())
                == Some(if cfg!(windows) { "obj" } else { "o" })
    }));
}

#[test]
fn build_file_preserves_existing_static_library_on_archive_failure() {
    let dir = TestDir::new("ql-driver-archive-fail-preserve-existing");
    let source = dir.write(
        "math.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}
"#,
    );
    let output_relative = if cfg!(windows) {
        "artifacts/stale.lib"
    } else {
        "artifacts/libstale.a"
    };
    let output = dir.path().join(output_relative);
    dir.write(output_relative, "old-staticlib");
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_archive_failure_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("static library build should fail");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(
        fs::read_to_string(&output).expect("read preserved static library artifact"),
        "old-staticlib"
    );
}

#[test]
fn object_backed_emission_prepare_failure_preserves_ir_and_skips_object_compile() {
    let dir = TestDir::new("ql-driver-object-backed-prepare-fail");
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/math.lib"
    } else {
        "artifacts/libmath.a"
    });
    fs::create_dir_all(output.parent().expect("output should have a parent"))
        .expect("create output directory");

    let error = run_object_backed_final_artifact(
        &output,
        "define i64 @ql_0_add_one(i64 %value) { ret i64 %value }\n",
        &ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        false,
        |_, workspace| {
            Err(BuildError::Toolchain {
                error: ToolchainError::NotFound {
                    tool: "archiver",
                    hint: "test prepare failure".to_owned(),
                },
                preserved_artifacts: workspace.preserved_ir(),
            })
        },
        |toolchain, workspace| {
            toolchain.archive_object_to_static_library(
                workspace.intermediate_object(),
                &workspace.temp_output_path,
            )
        },
    )
    .expect_err("object-backed prepare failure should stop before object compilation");

    let preserved = error
        .preserved_artifacts()
        .expect("prepare failure should preserve generated LLVM IR");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(preserved.len(), 1);
    assert!(preserved[0].exists(), "intermediate LLVM IR should remain");
    assert!(
        preserved[0]
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.contains(".codegen.ll")),
        "unexpected preserved artifact path: {}",
        preserved[0].display()
    );
    let object_leftovers = fs::read_dir(dir.path().join("artifacts"))
        .expect("read output directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.contains(".codegen."))
                && path.extension().and_then(|extension| extension.to_str())
                    == Some(object_extension())
        })
        .collect::<Vec<_>>();
    assert!(
        object_leftovers.is_empty(),
        "prepare failure should stop before compiling an intermediate object"
    );
}

#[test]
fn build_file_preserves_existing_dynamic_library_on_link_failure() {
    let dir = TestDir::new("ql-driver-dylib-link-fail-preserve-existing");
    let source = dir.write(
        "ffi_export.ql",
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    let output_relative = if cfg!(windows) {
        "artifacts/stale.dll"
    } else if cfg!(target_os = "macos") {
        "artifacts/libstale.dylib"
    } else {
        "artifacts/libstale.so"
    };
    let output = dir.path().join(output_relative);
    dir.write(output_relative, "old-dylib");
    let options = BuildOptions {
        emit: BuildEmit::DynamicLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions {
            clang: Some(mock_link_failure_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options).expect_err("dynamic library build should fail");

    assert!(matches!(&error, BuildError::Toolchain { .. }));
    assert_eq!(
        fs::read_to_string(&output).expect("read preserved dynamic library artifact"),
        "old-dylib"
    );
}

#[test]
fn build_file_surfaces_escaping_closure_analysis_diagnostics() {
    let dir = TestDir::new("ql-driver-unsupported");
    let source = dir.write(
        "unsupported.ql",
        r#"
fn main() -> Int {
    var base = 1
    let capture = move () => base
    return capture()
}
"#,
    );

    let error = build_file(&source, &BuildOptions::default()).expect_err("build should fail");
    let diagnostics = error
        .diagnostics()
        .expect("unsupported codegen should return diagnostics");

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.message == "closures cannot capture the mutable local `base` yet"
    }));
    assert!(diagnostics.iter().all(|diagnostic| {
        !diagnostic
            .message
            .contains("could not resolve LLVM type for local")
            && !diagnostic
                .message
                .contains("could not infer LLVM type for MIR local")
    }));
}

#[test]
fn build_file_writes_llvm_ir_with_function_value_local_calls() {
    let dir = TestDir::new("ql-driver-function-values");
    let source = dir.write(
        "function_values.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}

fn main() -> Int {
    let f = add_one
    return f(41)
}
"#,
    );
    let output = dir.path().join("artifacts/function_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("function value local calls should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(
        rendered.contains("store { ptr, ptr } { ptr @ql_function_values_0_add_one__callable_env")
    );
    assert!(rendered.contains("%t3 = call i64 %t1(ptr %t2, i64 41)"));
    assert!(!rendered.contains("does not support first-class function values yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_method_value_local_calls() {
    let dir = TestDir::new("ql-driver-method-values");
    let source = dir.write(
        "method_values.ql",
        r#"
struct Box { value: Int }

impl Box {
    fn add(self, delta: Int) -> Int {
        return self.value + delta
    }
}

fn main() -> Int {
    let value = Box { value: 7 }
    let add = value.add
    return add(5)
}
"#,
    );
    let output = dir.path().join("artifacts/method_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("method value local calls should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_method_values_1_add__callable_env, ptr null }, ptr %l3_add"
    ));
    assert!(rendered.contains("call void @free(ptr %t8)"));
    assert!(rendered.contains("%t3 = call i64 @ql_method_values_1_add({ i64 } %t2, i64 5)"));
    assert!(rendered.contains("_add("));
    assert!(!rendered.contains("does not support first-class function values yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_non_capturing_closure_values() {
    let dir = TestDir::new("ql-driver-non-capturing-closure-values");
    let source = dir.write(
        "non_capturing_closure_values.ql",
        r#"
fn main() -> Int {
    let run = () => 41
    return run()
}
"#,
    );
    let output = dir.path().join("artifacts/non_capturing_closure_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("non-capturing closure values should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_non_capturing_closure_values_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("load { ptr, ptr }, ptr %l2_run"));
    assert!(rendered.contains("%t6 = call i64 %t4(ptr %t5)"));
    assert!(rendered.contains("define i64 @ql_non_capturing_closure_values_0_main__closure0() {"));
}

#[test]
fn build_file_writes_llvm_ir_with_parameterized_non_capturing_closure_values() {
    let dir = TestDir::new("ql-driver-parameterized-non-capturing-closure-values");
    let source = dir.write(
        "parameterized_non_capturing_closure_values.ql",
        r#"
fn main() -> Int {
    let run = (value) => value + 1
    let alias = run
    return alias(41)
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/parameterized_non_capturing_closure_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("parameterized non-capturing closure values should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(
        rendered
            .contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_parameterized_non_capturing_closure_values_0_main__closure0__callable_env, 0")
    );
    assert!(rendered.contains("%t4 = load { ptr, ptr }, ptr %l4_alias"));
    assert!(rendered.contains("%t7 = call i64 %t5(ptr %t6, i64 41)"));
    assert!(rendered.contains(
        "define i64 @ql_parameterized_non_capturing_closure_values_0_main__closure0(i64 %arg0)"
    ));
}

#[test]
fn build_file_writes_llvm_ir_with_typed_non_capturing_closure_values() {
    let dir = TestDir::new("ql-driver-typed-non-capturing-closure-values");
    let source = dir.write(
        "typed_non_capturing_closure_values.ql",
        r#"
fn main() -> Int {
    let run = (value: Int) => value + 1
    let alias = run
    return alias(41)
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/typed_non_capturing_closure_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("typed non-capturing closure values should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("%t0 = insertvalue { ptr, ptr } undef, ptr @ql_typed_non_capturing_closure_values_0_main__closure0__callable_env, 0"));
    assert!(rendered.contains("%t4 = load { ptr, ptr }, ptr %l4_alias"));
    assert!(rendered.contains("%t7 = call i64 %t5(ptr %t6, i64 41)"));
    assert!(
        rendered.contains(
            "define i64 @ql_typed_non_capturing_closure_values_0_main__closure0(i64 %arg0)"
        )
    );
}

#[test]
fn build_file_writes_llvm_ir_with_string_capturing_closure_values() {
    let dir = TestDir::new("ql-driver-string-capturing-closure-values");
    let source = dir.write(
        "string_capturing_closure_values.ql",
        r#"
const TARGET: String = "alpha"

fn main() -> Int {
    let captured = TARGET
    let run = () => if captured == TARGET { 41 } else { 0 }
    return run()
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/string_capturing_closure_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("string capturing closure values should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call i32 @memcmp"));
    assert!(rendered.contains("__closure0({ ptr, i64 } %arg0)"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(
        !rendered.contains("does not support capturing-closure control-flow call lowering yet")
    );
}

#[test]
fn build_file_writes_llvm_ir_with_callable_const_and_static_values() {
    let dir = TestDir::new("ql-driver-callable-const-static-values");
    let source = dir.write(
        "callable_const_static_values.ql",
        r#"
use APPLY_CONST as run_const
use APPLY_STATIC as run_static

fn add_one(value: Int) -> Int {
    return value + 1
}

const APPLY_CONST: (Int) -> Int = add_one
static APPLY_STATIC: (Int) -> Int = add_one

fn main() -> Int {
    let f = run_const
    let g = run_static
    return APPLY_CONST(10) + APPLY_STATIC(20) + f(30) + g(40)
}
"#,
    );
    let output = dir.path().join("artifacts/callable_const_static_values.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("callable const/static values should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("%t2 = call i64 %t0(ptr %t1, i64 10)"));
    assert!(rendered.contains("%t5 = call i64 %t3(ptr %t4, i64 20)"));
    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_callable_const_static_values_0_add_one__callable_env"
    ));
    assert!(!rendered.contains("does not support callable const/static values yet"));
    assert!(!rendered.contains("does not support imported value lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_callable_const_alias() {
    let dir = TestDir::new("ql-driver-cleanup-callable-const-alias");
    let source = dir.write(
        "cleanup_callable_const_alias.ql",
        r#"
use APPLY as run

fn add_one(value: Int) -> Int {
    return value + 1
}

const APPLY: (Int) -> Int = add_one

fn main() -> Int {
    defer run(41)
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_callable_const_alias.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup callable const alias should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");
    dump_ir_for_debug(&rendered);

    assert_eq!(artifact.path, output);
    assert!(
        rendered.contains("define i64 @ql_cleanup_callable_const_alias_0_add_one(i64 %arg0) {")
    );
    assert!(rendered.contains(
        "store { ptr, ptr } { ptr @ql_cleanup_callable_const_alias_0_add_one__callable_env"
    ));
    assert!(rendered.contains("%t4 = call i64 %t2(ptr %t3, i64 41)"));
    assert!(rendered.contains("define linkonce_odr i64 @ql_cleanup_callable_const_alias_0_add_one__callable_env(ptr %env, i64 %arg0)"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_fixed_array_for_loop() {
    let dir = TestDir::new("ql-driver-llvm-ir-for-array");
    let source = dir.write(
        "for_array.ql",
        r#"
fn main() -> Int {
    var total = 0
    for value in [1, 2, 3] {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir.path().join("artifacts/for_array.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with fixed-array for should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("define i32 @main()"));
    assert!(rendered.contains("for_await_setup"));
    assert!(!rendered.contains("@qlrt_async_iter_next"));
}

#[test]
fn build_file_writes_static_library_with_fixed_array_for_bodies() {
    let dir = TestDir::new("ql-driver-staticlib-for-array");
    let source = dir.write(
        "for_array_library.ql",
        r#"
fn total() -> Int {
    var total = 0
    for value in [1, 2, 3] {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/for_array_library.lib"
    } else {
        "artifacts/libfor_array_library.a"
    });

    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::StaticLibrary,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions {
                clang: Some(mock_success_invocation(&dir)),
                archiver: Some(mock_success_archiver_invocation(&dir)),
                ..ToolchainOptions::default()
            },
            module_identity: None,
            keep_codegen: false,
        },
    )
    .expect("static library build with fixed-array for should succeed");
    let rendered =
        fs::read_to_string(&artifact.path).expect("read generated static library placeholder");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered, "mock-staticlib");
}

#[test]
fn build_file_writes_static_library_with_dynamic_non_task_array_index_assignment() {
    let dir = TestDir::new("ql-driver-dynamic-array-index-assignment");
    let source = dir.write(
        "dynamic_array_index_assignment.ql",
        r#"
fn write_at(index: Int) -> Int {
    var values = [1, 2, 3]
    values[index] = 9
    return values[index]
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/dynamic_array_index_assignment.lib"
    } else {
        "artifacts/libdynamic_array_index_assignment.a"
    });

    build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::StaticLibrary,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions {
                clang: Some(mock_success_invocation(&dir)),
                archiver: Some(mock_success_archiver_invocation(&dir)),
                ..ToolchainOptions::default()
            },
            module_identity: None,
            keep_codegen: false,
        },
    )
    .expect("static library build with dynamic non-task array assignment should succeed");
    let rendered = fs::read_to_string(&output).expect("read generated static library placeholder");

    assert_eq!(rendered, "mock-staticlib");
}

#[test]
fn build_file_writes_static_library_with_nested_dynamic_non_task_array_index_assignment() {
    let dir = TestDir::new("ql-driver-dynamic-nested-array-index-assignment");
    let source = dir.write(
        "dynamic_nested_array_index_assignment.ql",
        r#"
fn write_cell(row: Int, col: Int) -> Int {
    var matrix = [[1, 2, 3], [4, 5, 6]]
    matrix[row][col] = 9
    return matrix[row][col]
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/dynamic_nested_array_index_assignment.lib"
    } else {
        "artifacts/libdynamic_nested_array_index_assignment.a"
    });

    build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::StaticLibrary,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions {
                clang: Some(mock_success_invocation(&dir)),
                archiver: Some(mock_success_archiver_invocation(&dir)),
                ..ToolchainOptions::default()
            },
            module_identity: None,
            keep_codegen: false,
        },
    )
    .expect("static library build with nested dynamic non-task array assignment should succeed");
    let rendered = fs::read_to_string(&output).expect("read generated static library placeholder");

    assert_eq!(rendered, "mock-staticlib");
}

#[test]
fn build_file_surfaces_cleanup_and_for_codegen_diagnostics_once_each() {
    let dir = TestDir::new("ql-driver-cleanup-for-unsupported");
    let source = dir.write(
        "cleanup_for.ql",
        r#"
extern "c" fn first()

fn main() -> Int {
    defer first()
    for value in [] {
        break
    }
    return 0
}
"#,
    );

    let error = build_file(&source, &BuildOptions::default()).expect_err("build should fail");
    let diagnostics = error
        .diagnostics()
        .expect("cleanup and for codegen rejection should return diagnostics");

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.message
                    == "LLVM IR backend foundation does not support cleanup lowering yet"
            })
            .count(),
        0
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.message
                    == "LLVM IR backend foundation does not support `for` lowering yet"
            })
            .count(),
        1
    );
    assert!(diagnostics.iter().all(|diagnostic| {
        !diagnostic
            .message
            .contains("could not resolve LLVM type for local")
            && !diagnostic
                .message
                .contains("could not infer LLVM type for MIR local")
    }));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_match_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-match-unsupported");
    let source = dir.write(
        "cleanup_match.ql",
        r#"
extern "c" fn first()
extern "c" fn second()

fn enabled() -> Bool {
    return true
}

fn main() -> Int {
    let flag = true
    defer match flag {
        true if enabled() => first(),
        _ => second(),
    }
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_match.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup match lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_match_callable_guard_alias() {
    let dir = TestDir::new("ql-driver-cleanup-match-callable-guard-alias");
    let source = dir.write(
        "cleanup_match_callable_guard_alias.ql",
        r#"
use READY as ready
use AMOUNT as amount

extern "c" fn sink(value: Int)
extern "c" fn second()

fn enabled() -> Bool {
    return true
}

fn measure() -> Int {
    return 7
}

const READY: () -> Bool = enabled
const AMOUNT: () -> Int = measure

fn main() -> Int {
    let flag = true
    defer match flag {
        true if ready() => sink(amount()),
        _ => second(),
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_match_callable_guard_alias.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup match callable guard alias should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call i1 %t"));
    assert!(rendered.contains("call i64 %t"));
    assert!(rendered.contains("call void @sink(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_string_match_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-string-match");
    let source = dir.write(
        "cleanup_string_match.ql",
        r#"
extern "c" fn first()
extern "c" fn second()
extern "c" fn third()

fn enabled() -> Bool {
    return true
}

fn score_first() -> Int {
    first()
    return 1
}

fn score_second() -> Int {
    second()
    return 2
}

fn score_third() -> Int {
    third()
    return 3
}

const ALPHA: String = "alpha"
static BETA: String = "beta"
const GAMMA: String = "gamma"
static DELTA: String = "delta"

const PICK_FIRST: () -> Int = score_first
static PICK_SECOND: () -> Int = score_second
const PICK_THIRD: () -> Int = score_third

fn main() -> Int {
    let cleanup_value = "beta"
    let call_value = "delta"
    defer match cleanup_value {
        ALPHA if enabled() => first(),
        BETA => second(),
        _ => third(),
    }
    defer (match call_value {
        GAMMA if enabled() => PICK_FIRST,
        DELTA => PICK_SECOND,
        _ => PICK_THIRD,
    })()
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_string_match.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup string match lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("call i32 @memcmp").count(), 4);
    assert!(rendered.contains("cleanup_match_arm"));
    assert!(rendered.contains("cleanup_call_match_arm"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_capturing_closure_string_match_call_roots() {
    let dir = TestDir::new("ql-driver-capturing-closure-string-match");
    let source = dir.write(
        "capturing_closure_string_match.ql",
        r#"
const ALPHA: String = "alpha"
static BETA: String = "beta"

fn main() -> Int {
    let offset = 40
    let left = (value: Int) => value + offset
    let right = (value: Int) => value + offset + 10
    let fallback = (value: Int) => value + offset + 20
    let direct_key = "delta"
    let binding_key = "beta"
    let chosen = match binding_key {
        ALPHA => left,
        BETA => right,
        _ => fallback,
    }
    let alias = chosen
    let second_left = (value: Int) => value + offset
    let second_right = (value: Int) => value + offset + 10
    let second_fallback = (value: Int) => value + offset + 20
    return (match direct_key {
        ALPHA => second_left,
        BETA => second_right,
        _ => second_fallback,
    })(1) + alias(2)
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/capturing_closure_string_match.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("capturing closure string match call roots should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("call i32 @memcmp").count(), 8);
    assert!(rendered.contains("ordinary_call_match_arm"));
    assert!(
        !rendered.contains("does not support capturing-closure control-flow call lowering yet")
    );
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_guarded_capturing_closure_string_match_call_roots() {
    let dir = TestDir::new("ql-driver-guarded-capturing-closure-string-match");
    let source = dir.write(
        "guarded_capturing_closure_string_match.ql",
        r#"
fn enabled() -> Bool {
    return true
}

const ALPHA: String = "alpha"
static BETA: String = "beta"

fn main() -> Int {
    let offset = 40
    let branch = false
    let left = (value: Int) => value + offset
    let right = (value: Int) => value + offset + 10
    let fallback = (value: Int) => value + offset + 20
    let direct_key = "alpha"
    let binding_key = "beta"
    let chosen = match binding_key {
        ALPHA if branch => left,
        BETA if enabled() => right,
        _ => fallback,
    }
    let alias = chosen
    let second_left = (value: Int) => value + offset
    let second_right = (value: Int) => value + offset + 10
    let second_fallback = (value: Int) => value + offset + 20
    return (match direct_key {
        ALPHA if enabled() => second_left,
        BETA if branch => second_right,
        _ => second_fallback,
    })(1) + alias(2)
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/guarded_capturing_closure_string_match.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("guarded capturing closure string match call roots should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call i32 @memcmp"));
    assert!(rendered.contains("ordinary_call_match_guard"));
    assert!(rendered.contains("ordinary_call_match_arm"));
    assert!(
        !rendered.contains("does not support capturing-closure control-flow call lowering yet")
    );
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_sequence_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-block-sequence");
    let source = dir.write(
        "cleanup_block_sequence.ql",
        r#"
extern "c" fn first()
extern "c" fn second()

fn main() -> Int {
    defer {
        first();
        second()
    }
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_block_sequence.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup block sequence lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_while_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-block-while");
    let source = dir.write(
        "cleanup_block_while.ql",
        r#"
fn running() -> Bool {
    return false
}

fn step() {
    return
}

fn main() -> Int {
    defer {
        while running() {
            step()
        }
    }
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_block_while.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup block while lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("cleanup_while_cond"));
    assert!(rendered.contains("cleanup_while_body"));
    assert!(rendered.contains("call i1 @ql_cleanup_block_while_0_running()"));
    assert!(rendered.contains("call void @ql_cleanup_block_while_1_step()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_while_break_continue_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-block-while-break-continue");
    let source = dir.write(
        "cleanup_block_while_break_continue.ql",
        r#"
extern "c" fn running() -> Bool
extern "c" fn stop() -> Bool
extern "c" fn step()
extern "c" fn after()

fn main() -> Int {
    defer {
        while running() {
            if stop() {
                break
            };
            step();
            continue;
            after();
        }
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_block_while_break_continue.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup block while break/continue lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("cleanup_while_cond"));
    assert!(rendered.contains("cleanup_while_body"));
    assert!(rendered.contains("call i1 @running()"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step()"));
    assert!(!rendered.contains("call void @after()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_loop_break_continue_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-block-loop-break-continue");
    let source = dir.write(
        "cleanup_block_loop_break_continue.ql",
        r#"
extern "c" fn stop() -> Bool
extern "c" fn step()
extern "c" fn after()

fn main() -> Int {
    defer {
        loop {
            if stop() {
                break
            };
            step();
            continue;
            after();
        }
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_block_loop_break_continue.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup block loop break/continue lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("cleanup_loop_body"));
    assert!(rendered.contains("cleanup_loop_end"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step()"));
    assert!(!rendered.contains("call void @after()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_for_lowering_for_fixed_shapes() {
    let dir = TestDir::new("ql-driver-cleanup-block-for-fixed-shapes");
    let source = dir.write(
        "cleanup_block_for_fixed_shapes.ql",
        r#"
extern "c" fn stop() -> Bool
extern "c" fn step(value: Int)
extern "c" fn finish(value: Int)

fn main() -> Int {
    defer {
        for value in [1, 2] {
            if stop() {
                break
            };
            step(value);
            continue;
            finish(value);
        }
        for item in (3, 4) {
            step(item);
            break;
            finish(item);
        }
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_block_for_fixed_shapes.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup block for lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("cleanup_for_cond"));
    assert!(rendered.contains("cleanup_for_tuple_item"));
    assert!(rendered.contains("call i1 @stop()"));
    assert!(rendered.contains("call void @step(i64"));
    assert!(!rendered.contains("call void @finish(i64"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_fixed_array_match_catch_all() {
    let dir = TestDir::new("ql-driver-fixed-array-match-catch-all");
    let source = dir.write(
        "fixed_array_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

fn main() -> Int {
    match [1, 2, 3] {
        [first, _, last] if first < last => sink(first + last),
        _ => sink(0),
    }

    defer match [4, 5, 6] {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/fixed_array_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("fixed-array match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 4);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_tuple_struct_match_catch_all() {
    let dir = TestDir::new("ql-driver-tuple-struct-match-catch-all");
    let source = dir.write(
        "tuple_struct_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn main() -> Int {
    let current = State { value: 3 }
    let cleanup_current = State { value: 6 }

    match (1, 2) {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (4, 5) {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match cleanup_current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/tuple_struct_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("tuple/struct match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 6);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-projected-aggregate-match-catch-all");
    let source = dir.write(
        "projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn main() -> Int {
    let bundle = Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }

    match bundle.pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match bundle.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match bundle.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match bundle.pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match bundle.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match bundle.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-import-alias-projected-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_projected_aggregate_match_catch_all.ql",
        r#"
use BUNDLE as bundle_alias
use CLEANUP_BUNDLE as cleanup_bundle_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

const BUNDLE: Bundle = Bundle {
    pair: (1, 2),
    current: State { value: 3 },
    values: [4, 5, 6],
}

const CLEANUP_BUNDLE: Bundle = Bundle {
    pair: (4, 5),
    current: State { value: 6 },
    values: [7, 8, 9],
}

fn main() -> Int {
    match bundle_alias.pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match bundle_alias.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match bundle_alias.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match cleanup_bundle_alias.pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match cleanup_bundle_alias.current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match cleanup_bundle_alias.values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_projected_aggregate_match_catch_all() {
    let dir =
        TestDir::new("ql-driver-import-alias-control-flow-projected-aggregate-match-catch-all");
    let source = dir.write(
            "import_alias_control_flow_projected_aggregate_match_catch_all.ql",
            r#"
use LEFT_BUNDLE as left_bundle_alias
use RIGHT_BUNDLE as right_bundle_alias
use CLEANUP_LEFT_BUNDLE as cleanup_left_bundle_alias
use CLEANUP_RIGHT_BUNDLE as cleanup_right_bundle_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

const LEFT_BUNDLE: Bundle = Bundle {
    pair: (1, 2),
    current: State { value: 3 },
    values: [4, 5, 6],
}

const RIGHT_BUNDLE: Bundle = Bundle {
    pair: (7, 8),
    current: State { value: 9 },
    values: [10, 11, 12],
}

const CLEANUP_LEFT_BUNDLE: Bundle = Bundle {
    pair: (4, 5),
    current: State { value: 6 },
    values: [7, 8, 9],
}

const CLEANUP_RIGHT_BUNDLE: Bundle = Bundle {
    pair: (13, 14),
    current: State { value: 15 },
    values: [16, 17, 18],
}

fn main() -> Int {
    let branch = true

    match (if branch { left_bundle_alias } else { right_bundle_alias }).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => left_bundle_alias, false => right_bundle_alias }).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { left_bundle_alias } else { right_bundle_alias }).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => cleanup_left_bundle_alias, false => cleanup_right_bundle_alias }).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { cleanup_left_bundle_alias } else { cleanup_right_bundle_alias }).current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => cleanup_left_bundle_alias, false => cleanup_right_bundle_alias }).values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/import_alias_control_flow_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias control-flow projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-control-flow-projected-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn main() -> Int {
    let left = Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }
    let right = Bundle {
        pair: (7, 8),
        current: State { value: 9 },
        values: [10, 11, 12],
    }
    let branch = true

    match (if branch { left } else { right }).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => left, false => right }).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { left } else { right }).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => left, false => right }).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { left } else { right }).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => left, false => right }).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("control-flow projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_nested_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-nested-projected-aggregate-match-catch-all");
    let source = dir.write(
        "nested_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

fn main() -> Int {
    let tuple_env = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (1, 2),
            },
        },
    }
    let state_env = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 3 },
            },
        },
    }
    let array_env = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [4, 5, 6],
            },
        },
    }

    match tuple_env.outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_env.outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match array_env.outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match tuple_env.outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_env.outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match array_env.outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/nested_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("nested projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_nested_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-import-alias-nested-projected-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_nested_projected_aggregate_match_catch_all.ql",
        r#"
use TUPLE_ENV as tuple_alias
use STATE_ENV as state_alias
use ARRAY_ENV as array_alias
use CLEANUP_TUPLE_ENV as cleanup_tuple_alias
use CLEANUP_STATE_ENV as cleanup_state_alias
use CLEANUP_ARRAY_ENV as cleanup_array_alias

extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

const TUPLE_ENV: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (1, 2),
        },
    },
}

const STATE_ENV: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 3 },
        },
    },
}

const ARRAY_ENV: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [4, 5, 6],
        },
    },
}

const CLEANUP_TUPLE_ENV: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (4, 5),
        },
    },
}

const CLEANUP_STATE_ENV: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 6 },
        },
    },
}

const CLEANUP_ARRAY_ENV: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [7, 8, 9],
        },
    },
}

fn main() -> Int {
    match tuple_alias.outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_alias.outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match array_alias.outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match cleanup_tuple_alias.outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match cleanup_state_alias.outer.payload.current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match cleanup_array_alias.outer.payload.values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_nested_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias nested projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_nested_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-control-flow-nested-projected-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_nested_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

fn main() -> Int {
    let tuple_left = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (1, 2),
            },
        },
    }
    let tuple_right = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (7, 8),
            },
        },
    }
    let state_left = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 3 },
            },
        },
    }
    let state_right = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 9 },
            },
        },
    }
    let array_left = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [4, 5, 6],
            },
        },
    }
    let array_right = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [10, 11, 12],
            },
        },
    }
    let branch = true

    match (if branch { tuple_left } else { tuple_right }).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => state_left, false => state_right }).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { array_left } else { array_right }).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => tuple_left, false => tuple_right }).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { state_left } else { state_right }).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => array_left, false => array_right }).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_nested_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("control-flow nested projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_nested_projected_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-nested-projected-aggregate-match-catch-all",
    );
    let source = dir.write(
            "import_alias_control_flow_nested_projected_aggregate_match_catch_all.ql",
            r#"
use LEFT_TUPLE as left_tuple_alias
use RIGHT_TUPLE as right_tuple_alias
use LEFT_STATE as left_state_alias
use RIGHT_STATE as right_state_alias
use LEFT_ARRAY as left_array_alias
use RIGHT_ARRAY as right_array_alias
use CLEANUP_LEFT_TUPLE as cleanup_left_tuple_alias
use CLEANUP_RIGHT_TUPLE as cleanup_right_tuple_alias
use CLEANUP_LEFT_STATE as cleanup_left_state_alias
use CLEANUP_RIGHT_STATE as cleanup_right_state_alias
use CLEANUP_LEFT_ARRAY as cleanup_left_array_alias
use CLEANUP_RIGHT_ARRAY as cleanup_right_array_alias

extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

const LEFT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (1, 2),
        },
    },
}

const RIGHT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (7, 8),
        },
    },
}

const LEFT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 3 },
        },
    },
}

const RIGHT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 9 },
        },
    },
}

const LEFT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [4, 5, 6],
        },
    },
}

const RIGHT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [10, 11, 12],
        },
    },
}

const CLEANUP_LEFT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (4, 5),
        },
    },
}

const CLEANUP_RIGHT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (13, 14),
        },
    },
}

const CLEANUP_LEFT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 6 },
        },
    },
}

const CLEANUP_RIGHT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 15 },
        },
    },
}

const CLEANUP_LEFT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [7, 8, 9],
        },
    },
}

const CLEANUP_RIGHT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [16, 17, 18],
        },
    },
}

fn main() -> Int {
    let branch = true

    match (if branch { left_tuple_alias } else { right_tuple_alias }).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => left_state_alias, false => right_state_alias }).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { left_array_alias } else { right_array_alias }).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => cleanup_left_tuple_alias, false => cleanup_right_tuple_alias }).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { cleanup_left_state_alias } else { cleanup_right_state_alias }).outer.payload.current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => cleanup_left_array_alias, false => cleanup_right_array_alias }).outer.payload.values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/import_alias_control_flow_nested_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "import-alias control-flow nested projected aggregate match catch-all should emit LLVM IR",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_question_wrapped_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-question-wrapped-projected-aggregate-match-catch-all");
    let source = dir.write(
        "question_wrapped_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn bundle_value() -> Bundle {
    return Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }
}

fn main() -> Int {
    match (bundle_value()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (bundle_value()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (bundle_value()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (bundle_value()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (bundle_value()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (bundle_value()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/question_wrapped_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("question-wrapped projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_question_wrapped_projected_aggregate_match_catch_all()
 {
    let dir =
        TestDir::new("ql-driver-import-alias-question-wrapped-projected-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_question_wrapped_projected_aggregate_match_catch_all.ql",
        r#"
use bundle_value as bundle_alias
use cleanup_bundle_value as cleanup_bundle_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn bundle_value() -> Bundle {
    return Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }
}

fn cleanup_bundle_value() -> Bundle {
    return Bundle {
        pair: (4, 5),
        current: State { value: 6 },
        values: [7, 8, 9],
    }
}

fn main() -> Int {
    match (bundle_alias()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (bundle_alias()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (bundle_alias()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (cleanup_bundle_alias()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (cleanup_bundle_alias()).current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match (cleanup_bundle_alias()).values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_question_wrapped_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "import-alias question-wrapped projected aggregate match catch-all should emit LLVM IR",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_question_wrapped_projected_aggregate_match_catch_all()
 {
    let dir =
        TestDir::new("ql-driver-control-flow-question-wrapped-projected-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_question_wrapped_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn bundle_value() -> Bundle {
    return Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }
}

fn alt_bundle_value() -> Bundle {
    return Bundle {
        pair: (7, 8),
        current: State { value: 9 },
        values: [10, 11, 12],
    }
}

fn main() -> Int {
    let branch = true

    match ((if branch { bundle_value } else { alt_bundle_value })()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match branch { true => bundle_value, false => alt_bundle_value })()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if branch { bundle_value } else { alt_bundle_value })()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match branch { true => bundle_value, false => alt_bundle_value })()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if branch { bundle_value } else { alt_bundle_value })()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match ((match branch { true => bundle_value, false => alt_bundle_value })()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_question_wrapped_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "control-flow question-wrapped projected aggregate match catch-all should emit LLVM IR",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_question_wrapped_projected_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-question-wrapped-projected-aggregate-match-catch-all",
    );
    let source = dir.write(
            "import_alias_control_flow_question_wrapped_projected_aggregate_match_catch_all.ql",
            r#"
use bundle_value as bundle_alias
use alt_bundle_value as alt_bundle_alias
use cleanup_bundle_value as cleanup_bundle_alias
use cleanup_alt_bundle_value as cleanup_alt_bundle_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

struct Bundle {
    pair: (Int, Int),
    current: State,
    values: [Int; 3],
}

fn bundle_value() -> Bundle {
    return Bundle {
        pair: (1, 2),
        current: State { value: 3 },
        values: [4, 5, 6],
    }
}

fn alt_bundle_value() -> Bundle {
    return Bundle {
        pair: (7, 8),
        current: State { value: 9 },
        values: [10, 11, 12],
    }
}

fn cleanup_bundle_value() -> Bundle {
    return Bundle {
        pair: (4, 5),
        current: State { value: 6 },
        values: [7, 8, 9],
    }
}

fn cleanup_alt_bundle_value() -> Bundle {
    return Bundle {
        pair: (13, 14),
        current: State { value: 15 },
        values: [16, 17, 18],
    }
}

fn main() -> Int {
    let branch = true

    match ((if branch { bundle_alias } else { alt_bundle_alias })()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match branch { true => bundle_alias, false => alt_bundle_alias })()).current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if branch { bundle_alias } else { alt_bundle_alias })()).values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match branch { true => cleanup_bundle_alias, false => cleanup_alt_bundle_alias })()).pair {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if branch { cleanup_bundle_alias } else { cleanup_alt_bundle_alias })()).current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match ((match branch { true => cleanup_bundle_alias, false => cleanup_alt_bundle_alias })()).values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
        );
    let output = dir.path().join(
            "artifacts/import_alias_control_flow_question_wrapped_projected_aggregate_match_catch_all.ll",
        );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "import-alias control-flow question-wrapped projected aggregate match catch-all should emit LLVM IR",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_question_wrapped_nested_projected_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-question-wrapped-nested-projected-aggregate-match-catch-all");
    let source = dir.write(
        "question_wrapped_nested_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

fn main() -> Int {
    let tuple_env = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (1, 2),
            },
        },
    }
    let state_env = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 3 },
            },
        },
    }
    let array_env = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [4, 5, 6],
            },
        },
    }

    match (tuple_env).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (state_env).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (array_env).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (tuple_env).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (state_env).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (array_env).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/question_wrapped_nested_projected_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("question-wrapped nested projected aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_question_wrapped_nested_projected_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-question-wrapped-nested-projected-aggregate-match-catch-all",
    );
    let source = dir.write(
        "import_alias_question_wrapped_nested_projected_aggregate_match_catch_all.ql",
        r#"
use TUPLE_ENV as tuple_alias
use STATE_ENV as state_alias
use ARRAY_ENV as array_alias
use CLEANUP_TUPLE_ENV as cleanup_tuple_alias
use CLEANUP_STATE_ENV as cleanup_state_alias
use CLEANUP_ARRAY_ENV as cleanup_array_alias

extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

const TUPLE_ENV: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (1, 2),
        },
    },
}

const STATE_ENV: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 3 },
        },
    },
}

const ARRAY_ENV: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [4, 5, 6],
        },
    },
}

const CLEANUP_TUPLE_ENV: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (4, 5),
        },
    },
}

const CLEANUP_STATE_ENV: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 6 },
        },
    },
}

const CLEANUP_ARRAY_ENV: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [7, 8, 9],
        },
    },
}

fn main() -> Int {
    match (tuple_alias).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (state_alias).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (array_alias).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (cleanup_tuple_alias).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (cleanup_state_alias).outer.payload.current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match (cleanup_array_alias).outer.payload.values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
        "artifacts/import_alias_question_wrapped_nested_projected_aggregate_match_catch_all.ll",
    );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "import-alias question-wrapped nested projected aggregate match catch-all should emit LLVM IR",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_question_wrapped_nested_projected_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-control-flow-question-wrapped-nested-projected-aggregate-match-catch-all",
    );
    let source = dir.write(
        "control_flow_question_wrapped_nested_projected_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

fn main() -> Int {
    let tuple_left = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (1, 2),
            },
        },
    }
    let tuple_right = TupleEnvelope {
        outer: TupleOuter {
            payload: TuplePayload {
                values: (7, 8),
            },
        },
    }
    let state_left = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 3 },
            },
        },
    }
    let state_right = StateEnvelope {
        outer: StateOuter {
            payload: StatePayload {
                current: State { value: 9 },
            },
        },
    }
    let array_left = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [4, 5, 6],
            },
        },
    }
    let array_right = ArrayEnvelope {
        outer: ArrayOuter {
            payload: ArrayPayload {
                values: [10, 11, 12],
            },
        },
    }
    let branch = true

    match ((if branch { tuple_left } else { tuple_right })).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match branch { true => state_left, false => state_right })).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if branch { array_left } else { array_right })).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match branch { true => tuple_left, false => tuple_right })).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if branch { state_left } else { state_right })).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match ((match branch { true => array_left, false => array_right })).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
        "artifacts/control_flow_question_wrapped_nested_projected_aggregate_match_catch_all.ll",
    );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "control-flow question-wrapped nested projected aggregate match catch-all should emit LLVM IR",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_question_wrapped_nested_projected_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-question-wrapped-nested-projected-aggregate-match-catch-all",
    );
    let source = dir.write(
            "import_alias_control_flow_question_wrapped_nested_projected_aggregate_match_catch_all.ql",
            r#"
use LEFT_TUPLE as left_tuple_alias
use RIGHT_TUPLE as right_tuple_alias
use LEFT_STATE as left_state_alias
use RIGHT_STATE as right_state_alias
use LEFT_ARRAY as left_array_alias
use RIGHT_ARRAY as right_array_alias
use CLEANUP_LEFT_TUPLE as cleanup_left_tuple_alias
use CLEANUP_RIGHT_TUPLE as cleanup_right_tuple_alias
use CLEANUP_LEFT_STATE as cleanup_left_state_alias
use CLEANUP_RIGHT_STATE as cleanup_right_state_alias
use CLEANUP_LEFT_ARRAY as cleanup_left_array_alias
use CLEANUP_RIGHT_ARRAY as cleanup_right_array_alias

extern "c" fn sink(value: Int)

struct TuplePayload {
    values: (Int, Int),
}

struct TupleOuter {
    payload: TuplePayload,
}

struct TupleEnvelope {
    outer: TupleOuter,
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct StateOuter {
    payload: StatePayload,
}

struct StateEnvelope {
    outer: StateOuter,
}

struct ArrayPayload {
    values: [Int; 3],
}

struct ArrayOuter {
    payload: ArrayPayload,
}

struct ArrayEnvelope {
    outer: ArrayOuter,
}

const LEFT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (1, 2),
        },
    },
}

const RIGHT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (7, 8),
        },
    },
}

const LEFT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 3 },
        },
    },
}

const RIGHT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 9 },
        },
    },
}

const LEFT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [4, 5, 6],
        },
    },
}

const RIGHT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [10, 11, 12],
        },
    },
}

const CLEANUP_LEFT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (4, 5),
        },
    },
}

const CLEANUP_RIGHT_TUPLE: TupleEnvelope = TupleEnvelope {
    outer: TupleOuter {
        payload: TuplePayload {
            values: (13, 14),
        },
    },
}

const CLEANUP_LEFT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 6 },
        },
    },
}

const CLEANUP_RIGHT_STATE: StateEnvelope = StateEnvelope {
    outer: StateOuter {
        payload: StatePayload {
            current: State { value: 15 },
        },
    },
}

const CLEANUP_LEFT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [7, 8, 9],
        },
    },
}

const CLEANUP_RIGHT_ARRAY: ArrayEnvelope = ArrayEnvelope {
    outer: ArrayOuter {
        payload: ArrayPayload {
            values: [16, 17, 18],
        },
    },
}

fn main() -> Int {
    let branch = true

    match ((if branch { left_tuple_alias } else { right_tuple_alias })).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match branch { true => left_state_alias, false => right_state_alias })).outer.payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if branch { left_array_alias } else { right_array_alias })).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match branch { true => cleanup_left_tuple_alias, false => cleanup_right_tuple_alias })).outer.payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if branch { cleanup_left_state_alias } else { cleanup_right_state_alias })).outer.payload.current {
        State { value } if value == 6 => sink(value),
        _ => sink(0),
    }

    defer match ((match branch { true => cleanup_left_array_alias, false => cleanup_right_array_alias })).outer.payload.values {
        [first, middle, last] if middle == 8 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
        );
    let output = dir.path().join(
            "artifacts/import_alias_control_flow_question_wrapped_nested_projected_aggregate_match_catch_all.ll",
        );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "import-alias control-flow question-wrapped nested projected aggregate match catch-all should emit LLVM IR",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn main() -> Int {
    match pair_value() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_value() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match values() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match pair_value() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_value() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match values() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-import-alias-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_call_root_aggregate_match_catch_all.ql",
        r#"
use pair_value as pair_alias
use state_value as state_alias
use values as values_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn main() -> Int {
    match pair_alias() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_alias() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match values_alias() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match pair_alias() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_alias() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match values_alias() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-control-flow-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn alt_pair_value() -> (Int, Int) {
    return (7, 8)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn alt_state_value() -> State {
    return State { value: 9 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn alt_values() -> [Int; 3] {
    return [10, 11, 12]
}

fn main() -> Int {
    let branch = true

    match (if branch { pair_value } else { alt_pair_value })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => state_value, false => alt_state_value })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { values } else { alt_values })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => pair_value, false => alt_pair_value })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { state_value } else { alt_state_value })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => values, false => alt_values })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("control-flow call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_call_root_aggregate_match_catch_all() {
    let dir =
        TestDir::new("ql-driver-import-alias-control-flow-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_control_flow_call_root_aggregate_match_catch_all.ql",
        r#"
use pair_value as pair_alias
use alt_pair_value as alt_pair_alias
use state_value as state_alias
use alt_state_value as alt_state_alias
use values as values_alias
use alt_values as alt_values_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn alt_pair_value() -> (Int, Int) {
    return (7, 8)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn alt_state_value() -> State {
    return State { value: 9 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn alt_values() -> [Int; 3] {
    return [10, 11, 12]
}

fn main() -> Int {
    let branch = true

    match (if branch { pair_alias } else { alt_pair_alias })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => state_alias, false => alt_state_alias })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { values_alias } else { alt_values_alias })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => pair_alias, false => alt_pair_alias })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { state_alias } else { alt_state_alias })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => values_alias, false => alt_values_alias })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_control_flow_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias control-flow call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_question_wrapped_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-question-wrapped-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "question_wrapped_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn main() -> Int {
    match pair_value() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_value() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match values() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match pair_value() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_value() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match values() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/question_wrapped_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("question-wrapped call-root aggregate match catch-all should build");

    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_question_wrapped_call_root_aggregate_match_catch_all()
 {
    let dir =
        TestDir::new("ql-driver-import-alias-question-wrapped-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_question_wrapped_call_root_aggregate_match_catch_all.ql",
        r#"
use pair_value as pair_alias
use state_value as state_alias
use values as values_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn main() -> Int {
    match pair_alias() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_alias() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match values_alias() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match pair_alias() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_alias() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match values_alias() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_question_wrapped_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias question-wrapped call-root aggregate match catch-all should build");

    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_question_wrapped_call_root_aggregate_match_catch_all()
 {
    let dir =
        TestDir::new("ql-driver-control-flow-question-wrapped-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_question_wrapped_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn alt_pair_value() -> (Int, Int) {
    return (7, 8)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn alt_state_value() -> State {
    return State { value: 9 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn alt_values() -> [Int; 3] {
    return [10, 11, 12]
}

fn main() -> Int {
    let branch = true

    match (if branch { pair_value } else { alt_pair_value })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => state_value, false => alt_state_value })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { values } else { alt_values })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => pair_value, false => alt_pair_value })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { state_value } else { alt_state_value })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => values, false => alt_values })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_question_wrapped_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("control-flow question-wrapped call-root aggregate match catch-all should build");

    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_question_wrapped_call_root_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-question-wrapped-call-root-aggregate-match-catch-all",
    );
    let source = dir.write(
        "import_alias_control_flow_question_wrapped_call_root_aggregate_match_catch_all.ql",
        r#"
use pair_value as pair_alias
use alt_pair_value as alt_pair_alias
use state_value as state_alias
use alt_state_value as alt_state_alias
use values as values_alias
use alt_values as alt_values_alias

extern "c" fn sink(value: Int)

struct State {
    value: Int,
}

fn pair_value() -> (Int, Int) {
    return (1, 2)
}

fn alt_pair_value() -> (Int, Int) {
    return (7, 8)
}

fn state_value() -> State {
    return State { value: 3 }
}

fn alt_state_value() -> State {
    return State { value: 9 }
}

fn values() -> [Int; 3] {
    return [4, 5, 6]
}

fn alt_values() -> [Int; 3] {
    return [10, 11, 12]
}

fn main() -> Int {
    let branch = true

    match (if branch { pair_alias } else { alt_pair_alias })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match branch { true => state_alias, false => alt_state_alias })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if branch { values_alias } else { alt_values_alias })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match branch { true => pair_alias, false => alt_pair_alias })() {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if branch { state_alias } else { alt_state_alias })() {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match branch { true => values_alias, false => alt_values_alias })() {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
            "artifacts/import_alias_control_flow_question_wrapped_call_root_aggregate_match_catch_all.ll",
        );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "import-alias control-flow question-wrapped call-root aggregate match catch-all should build",
        );

    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_question_wrapped_nested_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-question-wrapped-nested-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "question_wrapped_nested_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base + 1, base + 2],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn main() -> Int {
    match (tuple_env(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (state_env(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (array_env(4)).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    match (deep_env(6)).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (tuple_env(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (state_env(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (array_env(4)).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (deep_env(6)).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/question_wrapped_nested_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("question-wrapped nested call-root aggregate match catch-all should build");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 16);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_question_wrapped_nested_call_root_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-question-wrapped-nested-call-root-aggregate-match-catch-all",
    );
    let source = dir.write(
        "import_alias_question_wrapped_nested_call_root_aggregate_match_catch_all.ql",
        r#"
use array_env as arrays
use tuple_env as tuples
use state_env as states
use deep_env as deep

extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base + 1, base + 2],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn main() -> Int {
    match (tuples(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (states(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (arrays(4)).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    match (deep(6)).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (tuples(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (states(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (arrays(4)).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (deep(6)).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
        "artifacts/import_alias_question_wrapped_nested_call_root_aggregate_match_catch_all.ll",
    );
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "import-alias question-wrapped nested call-root aggregate match catch-all should build",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 16);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-control-flow-question-wrapped-nested-call-root-aggregate-match-catch-all",
    );
    let source = dir.write(
        "control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn alt_tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base + 2, base + 3),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn alt_state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base + 1 },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn alt_deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base + 3, base + 4, base + 5],
            },
        },
    }
}

fn main() -> Int {
    match ((if true { tuple_env } else { alt_tuple_env })(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match true { true => state_env, false => alt_state_env })(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if true { deep_env } else { alt_deep_env })(4)).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match true { true => tuple_env, false => alt_tuple_env })(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if true { state_env } else { alt_state_env })(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match ((match true { true => deep_env, false => alt_deep_env })(4)).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
        "artifacts/control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all.ll",
    );
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "control-flow question-wrapped nested call-root aggregate match catch-all should build",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-question-wrapped-nested-call-root-aggregate-match-catch-all",
    );
    let source = dir.write(
        "import_alias_control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all.ql",
        r#"
use tuple_env as tuples
use alt_tuple_env as alt_tuples
use state_env as states
use alt_state_env as alt_states
use deep_env as deep
use alt_deep_env as alt_deep

extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn alt_tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base + 2, base + 3),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn alt_state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base + 1 },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn alt_deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base + 3, base + 4, base + 5],
            },
        },
    }
}

fn main() -> Int {
    match ((if true { tuples } else { alt_tuples })(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match ((match true { true => states, false => alt_states })(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match ((if true { deep } else { alt_deep })(4)).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match ((match true { true => tuples, false => alt_tuples })(1)).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match ((if true { states } else { alt_states })(3)).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match ((match true { true => deep, false => alt_deep })(4)).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir.path().join(
            "artifacts/import_alias_control_flow_question_wrapped_nested_call_root_aggregate_match_catch_all.ll",
        );
    let artifact = build_file(
            &source,
            &BuildOptions {
                emit: BuildEmit::LlvmIr,
                profile: BuildProfile::Debug,
                output: Some(output.clone()),
                c_header: None,
                toolchain: ToolchainOptions::default(),
                module_identity: None,
                keep_codegen: false,
                frontend: Default::default(),
            },
        )
        .expect(
            "import-alias control-flow question-wrapped nested call-root aggregate match catch-all should build",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_nested_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-nested-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "nested_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base + 1, base + 2],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn main() -> Int {
    match tuple_env(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match state_env(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match array_env(4).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    match deep_env(6).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match tuple_env(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match state_env(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match array_env(4).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match deep_env(6).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/nested_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("nested call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 16);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_nested_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-import-alias-nested-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "import_alias_nested_call_root_aggregate_match_catch_all.ql",
        r#"
use array_env as arrays
use tuple_env as tuples
use state_env as states
use deep_env as deep

extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base + 1, base + 2],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn main() -> Int {
    match tuples(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match states(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match arrays(4).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    match deep(6).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match tuples(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match states(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match arrays(4).payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match deep(6).outer.payload.values {
        [first, middle, last] if middle == 7 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_nested_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("import-alias nested call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 16);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_control_flow_nested_call_root_aggregate_match_catch_all() {
    let dir = TestDir::new("ql-driver-control-flow-nested-call-root-aggregate-match-catch-all");
    let source = dir.write(
        "control_flow_nested_call_root_aggregate_match_catch_all.ql",
        r#"
extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn alt_tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base + 2, base + 3),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn alt_state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base + 1 },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn alt_deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base + 3, base + 4, base + 5],
            },
        },
    }
}

fn main() -> Int {
    match (if true { tuple_env } else { alt_tuple_env })(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match true { true => state_env, false => alt_state_env })(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if true { deep_env } else { alt_deep_env })(4).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match true { true => tuple_env, false => alt_tuple_env })(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if true { state_env } else { alt_state_env })(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match true { true => deep_env, false => alt_deep_env })(4).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/control_flow_nested_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("control-flow nested call-root aggregate match catch-all should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_control_flow_nested_call_root_aggregate_match_catch_all()
 {
    let dir = TestDir::new(
        "ql-driver-import-alias-control-flow-nested-call-root-aggregate-match-catch-all",
    );
    let source = dir.write(
        "import_alias_control_flow_nested_call_root_aggregate_match_catch_all.ql",
        r#"
use tuple_env as tuples
use alt_tuple_env as alt_tuples
use state_env as states
use alt_state_env as alt_states
use deep_env as deep
use alt_deep_env as alt_deep

extern "c" fn sink(value: Int)

struct ArrayPayload {
    values: [Int; 3],
}

struct TuplePayload {
    values: (Int, Int),
}

struct State {
    value: Int,
}

struct StatePayload {
    current: State,
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct StateEnvelope {
    payload: StatePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn alt_tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base + 2, base + 3),
        },
    }
}

fn state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base },
        },
    }
}

fn alt_state_env(base: Int) -> StateEnvelope {
    return StateEnvelope {
        payload: StatePayload {
            current: State { value: base + 1 },
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1, base + 2],
            },
        },
    }
}

fn alt_deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base + 3, base + 4, base + 5],
            },
        },
    }
}

fn main() -> Int {
    match (if true { tuples } else { alt_tuples })(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    match (match true { true => states, false => alt_states })(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    match (if true { deep } else { alt_deep })(4).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    defer match (match true { true => tuples, false => alt_tuples })(1).payload.values {
        (left, right) if left < right => sink(left + right),
        _ => sink(0),
    }

    defer match (if true { states } else { alt_states })(3).payload.current {
        State { value } if value == 3 => sink(value),
        _ => sink(0),
    }

    defer match (match true { true => deep, false => alt_deep })(4).outer.payload.values {
        [first, middle, last] if middle == 5 => sink(first + middle + last),
        _ => sink(0),
    }

    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_control_flow_nested_call_root_aggregate_match_catch_all.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect(
        "import-alias control-flow nested call-root aggregate match catch-all should emit LLVM IR",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("extractvalue { i64, i64 }"));
    assert!(rendered.contains("extractvalue { i64 }"));
    assert!(rendered.contains("extractvalue [3 x i64]"));
    assert!(rendered.contains("cleanup_match_arm_"));
    assert!(rendered.matches("call void @sink").count() >= 12);
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_block_guard_scrutinee_and_value_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-block-guard-scrutinee-value");
    let source = dir.write(
        "cleanup_block_guard_scrutinee_value.ql",
        r#"
extern "c" fn note()
extern "c" fn first()
extern "c" fn second()
extern "c" fn sink(value: Int)

fn enabled() -> Bool {
    return true
}

fn main() -> Int {
    let flag = true
    defer if {
        note();
        enabled()
    } {
        match {
            note();
            flag
        } {
            true => sink({
                note();
                1
            }),
            false => second(),
        }
    } else {
        first()
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_block_guard_scrutinee_value.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup guard/scrutinee/value block lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call void @note()"));
    assert!(rendered.contains("call void @first()"));
    assert!(rendered.contains("call void @second()"));
    assert!(rendered.contains("call void @sink(i64 1)"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_question_mark_lowering() {
    let dir = TestDir::new("ql-driver-match-question-unsupported");
    let source = dir.write(
        "match_question.ql",
        r#"
fn enabled() -> Bool {
    return false
}

fn helper() -> Int {
    let flag = true
    return match flag {
        true if enabled() => 1,
        false => 0,
    }
}

fn main() -> Int {
    return helper()
}
"#,
    );
    let output = dir.path().join("artifacts/match_question.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("match + question-mark lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("define i64 @ql_match_question_2_main()"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_and_question_mark_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-question-mark-unsupported");
    let source = dir.write(
        "cleanup_question_mark.ql",
        r#"
extern "c" fn first()

fn helper() -> Int {
    return 1
}

fn main() -> Int {
    defer first()
    return helper()
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_question_mark.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup + question-mark lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call void @first()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_cleanup_internal_question_mark_lowering() {
    let dir = TestDir::new("ql-driver-cleanup-internal-question-mark-unsupported");
    let source = dir.write(
        "cleanup_internal_question_mark.ql",
        r#"
extern "c" fn first() -> Int

fn helper() -> Int {
    return first()
}

fn main() -> Int {
    defer helper()
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/cleanup_internal_question_mark.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("cleanup-internal question-mark lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call i64 @ql_cleanup_internal_question_mark_1_helper()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
    assert!(!rendered.contains("does not support `?` lowering yet"));
}

#[test]
fn build_file_surfaces_mutable_capture_diagnostics_once_each() {
    let dir = TestDir::new("ql-driver-cleanup-closure-value-unsupported");
    let source = dir.write(
        "cleanup_closure_value.ql",
        r#"
extern "c" fn first()

fn main() -> Int {
    defer first()
    var base = 1
    let capture = move () => base
    return capture()
}
"#,
    );

    let error = build_file(&source, &BuildOptions::default()).expect_err("build should fail");
    let diagnostics = error
        .diagnostics()
        .expect("cleanup and closure value codegen rejection should return diagnostics");

    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.message
                    == "LLVM IR backend foundation does not support cleanup lowering yet"
            })
            .count(),
        0
    );
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| {
                diagnostic.message == "closures cannot capture the mutable local `base` yet"
            })
            .count(),
        1
    );
    assert!(diagnostics.iter().all(|diagnostic| {
        !diagnostic
            .message
            .contains("could not resolve LLVM type for local")
            && !diagnostic
                .message
                .contains("could not infer LLVM type for MIR local")
    }));
}

#[test]
fn build_file_writes_llvm_ir_with_bool_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-bool-match");
    let source = dir.write(
        "bool_match.ql",
        r#"
fn main() -> Int {
    let flag = true
    return match flag {
        true => 1,
        false => 0,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/bool_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with bool match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("br i1"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_bool_partial_dynamic_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-bool-partial-dynamic-guard-match");
    let source = dir.write(
        "bool_partial_dynamic_guard_match.ql",
        r#"
fn main() -> Int {
    let flag = true
    let enabled = false
    return match flag {
        true if enabled => 1,
        false => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/bool_partial_dynamic_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with bool partial dynamic-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("load i1, ptr %l2_enabled"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_bool_dynamic_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-bool-dynamic-guard-match");
    let source = dir.write(
        "bool_dynamic_guard_match.ql",
        r#"
fn main() -> Int {
    let flag = true
    let enabled = false
    return match flag {
        true if enabled => 1,
        true => 2,
        false => 0,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/bool_dynamic_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with bool dynamic-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("load i1, ptr %l2_enabled"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_binding_index_operand() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-binding-index-operand");
    let source = dir.write(
        "match_guard_binding_index_operand.ql",
        r#"
fn main() -> Int {
    let values = [1, 3, 5]
    let value = 1
    return match value {
        current if values[current] < values[2] => 10,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_binding_index_operand.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard binding index operand should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("%l6_current"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr %l2_values, i64 0, i64 %"));
    assert!(rendered.contains("icmp slt i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_binding_projection_roots() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-binding-projection-roots");
    let source = dir.write(
        "match_guard_binding_projection_roots.ql",
        r#"
struct Slot {
    ready: Bool,
    value: Int,
}

struct State {
    slot: Slot,
}

fn main() -> Int {
    let state = State { slot: Slot { ready: true, value: 10 } }
    let pair = (10, 2)
    let values = [1, 7, 13]
    let left = match state {
        current if current.slot.ready => 10,
        _ => 0,
    }
    let middle = match pair {
        current if current[1] == 2 => 12,
        _ => 0,
    }
    let right = match values {
        current if current[0] == 1 => 20,
        _ => 0,
    }
    return left + middle + right
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_binding_projection_roots.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard binding projection roots should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("load i1"));
    assert!(rendered.contains("getelementptr inbounds { { i1, i64 } }"));
    assert!(rendered.contains("getelementptr inbounds { i64, i64 }"));
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_binding_catch_all_for_aggregate_scrutinees() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-binding-catch-all-aggregate-scrutinees");
    let source = dir.write(
        "match_binding_catch_all_aggregate_scrutinees.ql",
        r#"
struct Slot {
    ready: Bool,
    value: Int,
}

struct State {
    slot: Slot,
}

fn pick_state(state: State) -> Int {
    return match state {
        current => current.slot.value,
    }
}

fn pick_pair(pair: (Int, Int)) -> Int {
    return match pair {
        current => current[0] + current[1],
    }
}

fn pick_values(values: [Int; 3]) -> Int {
    return match values {
        current => current[0] + current[2],
    }
}

fn main() -> Int {
    return pick_state(State {
        slot: Slot { ready: true, value: 10 },
    }) + pick_pair((10, 2)) + pick_values([1, 7, 19])
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_binding_catch_all_aggregate_scrutinees.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match binding catch-all for aggregate scrutinees should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("define i64 @ql_").count() >= 4);
    assert!(rendered.contains("getelementptr inbounds { { i1, i64 } }"));
    assert!(rendered.contains("getelementptr inbounds { i64, i64 }"));
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_runtime_index_expr() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-runtime-index-expr");
    let source = dir.write(
        "match_guard_runtime_index_expr.ql",
        r#"
fn main() -> Int {
    let values = [1, 3, 5]
    let index = 0
    let value = 0
    return match value {
        current if values[index + 1] == values[current + 1] => 10,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_runtime_index_expr.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard runtime index expr should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.matches("add i64").count() >= 2);
    assert!(rendered.contains("getelementptr [3 x i64], ptr %l2_values, i64 0, i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_runtime_index_expr_for_item_aggregate_roots() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-runtime-index-expr-item-aggregate-roots");
    let source = dir.write(
        "match_guard_runtime_index_expr_item_aggregate_roots.ql",
        r#"
use LIMITS as INPUT

const VALUES: [Int; 3] = [1, 3, 5]
static LIMITS: [Int; 3] = [2, 4, 6]

struct State {
    offset: Int,
}

fn main() -> Int {
    let index = 0
    let state = State { offset: 1 }
    let first = match 0 {
        0 if VALUES[index + 1] == 3 => 10,
        _ => 0,
    }
    let second = match 0 {
        0 if INPUT[state.offset] == 4 => 12,
        _ => 0,
    }
    let third = match 0 {
        0 if LIMITS[index + state.offset + 1] == 6 => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_runtime_index_expr_item_aggregate_roots.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
            "llvm-ir build with runtime-indexed const/static/import aggregate match guards should succeed",
        );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.matches("insertvalue [3 x i64]").count() >= 9);
    assert!(rendered.matches("getelementptr [3 x i64]").count() >= 3);
    assert!(rendered.matches("icmp ult i64 %").count() >= 3);
    assert!(rendered.matches("add i64").count() >= 2);
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_direct_calls() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-direct-calls");
    let source = dir.write(
        "match_guard_direct_calls.ql",
        r#"
use shift as offset

fn enabled() -> Bool {
    return true
}

fn shift(value: Int, delta: Int) -> Int {
    return value + delta
}

fn main() -> Int {
    let first = match true {
        true if enabled() => 10,
        false => 0,
    }
    let second = match 20 {
        current if offset(delta: 2, value: current) == 22 => 32,
        _ => 0,
    }
    return first + second
}
"#,
    );
    let output = dir.path().join("artifacts/match_guard_direct_calls.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with direct scalar guard calls should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 2);
    assert!(rendered.matches("call i1 @ql_").count() >= 1);
    assert!(rendered.matches("call i64 @ql_").count() >= 1);
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_callable_alias_calls() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-callable-alias-calls");
    let source = dir.write(
        "match_guard_callable_alias_calls.ql",
        r#"
use READY as ready
use SHIFT as offset

fn enabled() -> Bool {
    return true
}

fn shift(value: Int, delta: Int) -> Int {
    return value + delta
}

const READY: () -> Bool = enabled
const SHIFT: (Int, Int) -> Int = shift

fn main() -> Int {
    let first = match true {
        true if ready() => 10,
        false => 0,
    }
    let second = match 20 {
        current if offset(current, 2) == 22 => 32,
        _ => 0,
    }
    return first + second
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_callable_alias_calls.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with callable alias scalar guard calls should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 2);
    assert!(rendered.contains("call i1 %t"));
    assert!(rendered.contains("call i64 %t"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_call_projection_roots() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-call-projection-roots");
    let source = dir.write(
        "match_guard_call_projection_roots.ql",
        r#"
struct State {
    value: Int,
}

fn pair(value: Int) -> (Int, Int) {
    return (0, value)
}

fn state(value: Int) -> State {
    return State { value: value }
}

fn values(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn main() -> Int {
    let first = match 22 {
        current if pair(current)[1] == 22 => 10,
        _ => 0,
    }
    let second = match 12 {
        current if state(current).value == 12 => 12,
        _ => 0,
    }
    let third = match 3 {
        current if values(current)[1] == 4 => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_call_projection_roots.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard call projection roots should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.matches("call { i64, i64 } @ql_").count() >= 1);
    assert!(rendered.matches("call { i64 } @ql_").count() >= 1);
    assert!(rendered.matches("call [3 x i64] @ql_").count() >= 1);
    assert!(rendered.contains("alloca { i64, i64 }"));
    assert!(rendered.contains("alloca { i64 }"));
    assert!(rendered.contains("alloca [3 x i64]"));
    assert!(rendered.contains("getelementptr inbounds { i64, i64 }"));
    assert!(rendered.contains("getelementptr inbounds { i64 }"));
    assert!(rendered.contains("getelementptr inbounds [3 x i64]"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_aggregate_call_args() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-aggregate-call-args");
    let source = dir.write(
        "match_guard_aggregate_call_args.ql",
        r#"
struct State {
    ready: Bool,
}

fn enabled(state: State) -> Bool {
    return state.ready
}

fn pair(value: Int) -> (Int, Int) {
    return (0, value)
}

fn matches(pair: (Int, Int), expected: Int) -> Bool {
    return pair[1] == expected
}

fn values(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn contains(values: [Int; 3], expected: Int) -> Bool {
    return values[1] == expected
}

fn main() -> Int {
    let state = State { ready: true }
    let first = match state {
        current if enabled(current) => 10,
        _ => 0,
    }
    let second = match 22 {
        current if matches(pair(current), 22) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if contains(values(current), 4) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_aggregate_call_args.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard aggregate call args should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.matches("call i1 @ql_").count() >= 3);
    assert!(rendered.contains("call i1 @ql_match_guard_aggregate_call_args_1_enabled({ i1 }"));
    assert!(
        rendered.contains("call i1 @ql_match_guard_aggregate_call_args_3_matches({ i64, i64 }")
    );
    assert!(rendered.contains("call i1 @ql_match_guard_aggregate_call_args_5_contains([3 x i64]"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_inline_aggregate_call_args() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-inline-aggregate-call-args");
    let source = dir.write(
        "match_guard_inline_aggregate_call_args.ql",
        r#"
struct State {
    ready: Bool,
}

fn enabled(state: State) -> Bool {
    return state.ready
}

fn matches(pair: (Int, Int), expected: Int) -> Bool {
    return pair[1] == expected
}

fn contains(values: [Int; 3], expected: Int) -> Bool {
    return values[1] == expected
}

fn main() -> Int {
    let first = match true {
        true if enabled(State { ready: true }) => 10,
        false => 0,
    }
    let second = match 22 {
        current if matches((0, current), 22) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if contains([current, current + 1, current + 2], 4) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_inline_aggregate_call_args.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard inline aggregate call args should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.matches("call i1 @ql_").count() >= 3);
    assert!(rendered.contains("insertvalue { i1 } undef, i1 true, 0"));
    assert!(rendered.contains("insertvalue { i64, i64 } undef, i64 0, 0"));
    assert!(rendered.contains("insertvalue [3 x i64] undef"));
    assert!(rendered.contains("add i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_inline_projection_roots() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-inline-projection-roots");
    let source = dir.write(
        "match_guard_inline_projection_roots.ql",
        r#"
struct State {
    value: Int,
}

fn main() -> Int {
    let value = 22
    let first = match value {
        current if (0, current)[1] == 22 => 10,
        _ => 0,
    }
    let second = match value {
        current if State { value: current }.value == 22 => 12,
        _ => 0,
    }
    let third = match 3 {
        current if [current, current + 1, current + 2][1] == 4 => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_inline_projection_roots.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard inline projection roots should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("define i64 @ql_match_guard_inline_projection_roots_1_main()"));
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.matches("icmp eq i64").count() >= 3);
    assert!(rendered.contains("add i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_item_backed_inline_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-item-backed-inline-combos");
    let source = dir.write(
        "match_guard_item_backed_inline_combos.ql",
        r#"
use LIMITS as INPUT
use check as enabled

static LIMITS: [Int; 3] = [3, 4, 5]

struct State {
    ready: Bool,
    value: Int,
}

static READY: State = State { ready: true, value: 22 }

fn check(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn main() -> Int {
    let state = State { ready: true, value: 7 }
    let first = match true {
        true if enabled(extra: true, state: state) => 10,
        false => 0,
    }
    let second = match 22 {
        current if (INPUT[0], current)[1] == READY.value => 12,
        _ => 0,
    }
    let third = match 3 {
        current if [INPUT[0], current + 1, INPUT[2]][current - 2] == 4 => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_item_backed_inline_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard item-backed inline combos should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64] undef, i64 3, 0"));
    assert!(rendered.contains("insertvalue { i1, i64 } undef, i1 true, 0"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_call_backed_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-call-backed-combos");
    let source = dir.write(
        "match_guard_call_backed_combos.ql",
        r#"
use values as items
use offset as slot

struct State {
    ready: Bool,
}

fn ready(flag: Bool) -> Bool {
    return flag
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn seed(value: Int) -> Int {
    return value
}

fn matches(pair: (Int, Int), expected: Int) -> Bool {
    return pair[1] == expected
}

fn values(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn main() -> Int {
    let first = match true {
        true if enabled(extra: ready(true), state: State { ready: ready(true) }) => 10,
        false => 0,
    }
    let second = match 22 {
        current if matches((seed(0), current), 22) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if items(current)[slot(current)] == 4 => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_call_backed_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard call-backed combos should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("insertvalue { i1 } undef, i1 %"));
    assert!(rendered.contains("insertvalue { i64, i64 }"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_call_root_nested_runtime_projection() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-call-root-nested-runtime-projection");
    let source = dir.write(
        "match_guard_call_root_nested_runtime_projection.ql",
        r#"
use bundle as pack
use matches as check

struct Bundle {
    values: [Int; 3],
}

fn bundle(seed: Int) -> Bundle {
    return Bundle { values: [seed, seed + 1, seed + 2] }
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn ready(value: Int) -> Bool {
    return value == 4
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn main() -> Int {
    let first = match 3 {
        current if pack(current).values[offset(current)] == 4 => 10,
        _ => 0,
    }
    let second = match 3 {
        current if ready(pack(current).values[offset(current)]) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if check(expected: 4, value: pack(current).values[offset(current)]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/match_guard_call_root_nested_runtime_projection.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard call-root nested runtime projection should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call { [3 x i64] } @ql_"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("getelementptr inbounds { [3 x i64] }, ptr"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_nested_call_root_inline_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-nested-call-root-inline-combos");
    let source = dir.write(
            "match_guard_nested_call_root_inline_combos.ql",
            r#"
use bundle as pack
use offset as slot
use matches as check

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn pair(left: Int, right: Int) -> (Int, Int) {
    return (left, right)
}

fn contains(values: [Int; 3], expected: Int) -> Bool {
    return values[0] == expected
}

fn main() -> Int {
    let first = match 3 {
        current if [pack(current)[slot(current)], current + 1, 6][0] == 4 => 10,
        _ => 0,
    }
    let second = match 22 {
        current if contains([pack(3)[slot(3)], current, 9], 4) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if check(expected: 4, value: pair(left: pack(current)[slot(current)], right: 8)[0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_nested_call_root_inline_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard nested call-root inline combos should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("insertvalue { i64, i64 }"));
    assert!(rendered.contains("getelementptr inbounds [3 x i64], ptr"));
    assert!(rendered.contains("getelementptr inbounds { i64, i64 }, ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_item_backed_nested_call_root_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-item-backed-nested-call-root-combos");
    let source = dir.write(
            "match_guard_item_backed_nested_call_root_combos.ql",
            r#"
use LIMITS as INPUT
use matches as check

static LIMITS: [Int; 3] = [4, 8, 9]

struct State {
    ready: Bool,
}

fn state(flag: Bool) -> State {
    return State { ready: flag }
}

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn main() -> Int {
    let first = match true {
        true if enabled(extra: INPUT[0] == bundle(3)[offset(3)], state: state(bundle(3)[offset(3)] == 4)) => 10,
        false => 0,
    }
    let second = match 3 {
        current if [bundle(current)[offset(current)], INPUT[1], INPUT[2]][0] == INPUT[0] => 12,
        _ => 0,
    }
    let third = match 3 {
        current if check(expected: INPUT[0], value: [bundle(current)[offset(current)], 8, 9][0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_item_backed_nested_call_root_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard item-backed nested call-root combos should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_call_backed_nested_call_root_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-call-backed-nested-call-root-combos");
    let source = dir.write(
            "match_guard_call_backed_nested_call_root_combos.ql",
            r#"
use bundle as pack
use offset as slot
use matches as check
use ready as flag

struct State {
    ready: Bool,
}

fn state(flag: Bool) -> State {
    return State { ready: flag }
}

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn ready(flag: Bool) -> Bool {
    return flag
}

fn seed(value: Int) -> Int {
    return value
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn main() -> Int {
    let first = match true {
        true if enabled(extra: flag(pack(3)[slot(3)] == 4), state: state(flag(pack(3)[slot(3)] == 4))) => 10,
        false => 0,
    }
    let second = match 3 {
        current if [pack(current)[slot(current)], seed(8), seed(9)][0] == seed(4) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if check(expected: seed(4), value: [pack(current)[slot(current)], seed(8), 9][0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_call_backed_nested_call_root_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard call-backed nested call-root combos should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_alias_backed_nested_call_root_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-alias-backed-nested-call-root-combos");
    let source = dir.write(
            "match_guard_alias_backed_nested_call_root_combos.ql",
            r#"
use bundle as pack
use offset as slot
use ready as flag
use enabled as allow
use state as make
use matches as check
use seed as literal

struct State {
    ready: Bool,
}

fn state(flag: Bool) -> State {
    return State { ready: flag }
}

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn ready(flag: Bool) -> Bool {
    return flag
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn seed(value: Int) -> Int {
    return value
}

fn main() -> Int {
    let first = match true {
        true if allow(extra: flag(pack(3)[slot(3)] == literal(4)), state: make(flag(pack(3)[slot(3)] == literal(4)))) => 10,
        false => 0,
    }
    let second = match 3 {
        current if [pack(current)[slot(current)], literal(8), literal(9)][0] == literal(4) => 12,
        _ => 0,
    }
    let third = match 3 {
        current if check(expected: literal(4), value: [pack(current)[slot(current)], literal(8), 9][0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_alias_backed_nested_call_root_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard alias-backed nested call-root combos should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i64 @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_binding_backed_nested_call_root_combos() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-binding-backed-nested-call-root-combos");
    let source = dir.write(
            "match_guard_binding_backed_nested_call_root_combos.ql",
            r#"
struct State {
    ready: Bool,
    value: Int,
}

fn state(flag: Bool, value: Int) -> State {
    return State { ready: flag, value: value }
}

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn main() -> Int {
    let first = match state(flag: true, value: 3) {
        current if enabled(extra: bundle(current.value)[offset(current.value)] == 4, state: current) => 10,
        _ => 0,
    }
    let second = match state(flag: true, value: 3) {
        current if [bundle(current.value)[offset(current.value)], current.value + 5, 9][0] == 4 => 12,
        _ => 0,
    }
    let third = match state(flag: true, value: 3) {
        current if matches(expected: 4, value: [bundle(current.value)[offset(current.value)], current.value, 9][0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_binding_backed_nested_call_root_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard binding-backed nested call-root combos should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call { i1, i64 } @ql_"));
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("getelementptr inbounds { i1, i64 }, ptr"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_projection_backed_nested_call_root_combos() {
    let dir =
        TestDir::new("ql-driver-llvm-ir-match-guard-projection-backed-nested-call-root-combos");
    let source = dir.write(
            "match_guard_projection_backed_nested_call_root_combos.ql",
            r#"
struct Slot {
    value: Int,
}

struct Config {
    slot: Slot,
}

struct State {
    ready: Bool,
}

fn state(flag: Bool) -> State {
    return State { ready: flag }
}

fn bundle(seed: Int) -> [Int; 3] {
    return [seed, seed + 1, seed + 2]
}

fn offset(value: Int) -> Int {
    return value - 2
}

fn enabled(state: State, extra: Bool) -> Bool {
    return state.ready && extra
}

fn matches(value: Int, expected: Int) -> Bool {
    return value == expected
}

fn main() -> Int {
    let config = Config {
        slot: Slot { value: 3 },
    }
    let first = match true {
        true if enabled(extra: bundle(config.slot.value)[offset(config.slot.value)] == 4, state: state(bundle(config.slot.value)[offset(config.slot.value)] == 4)) => 10,
        false => 0,
    }
    let second = match 3 {
        current if [bundle(config.slot.value)[offset(config.slot.value)], current + 5, 9][0] == 4 => 12,
        _ => 0,
    }
    let third = match 3 {
        current if matches(expected: 4, value: [bundle(config.slot.value)[offset(config.slot.value)], current, 9][0]) => 20,
        _ => 0,
    }
    return first + second + third
}
"#,
        );
    let output = dir
        .path()
        .join("artifacts/match_guard_projection_backed_nested_call_root_combos.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with match-guard projection-backed nested call-root combos should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.matches("_match_guard0").count() >= 3);
    assert!(rendered.contains("call [3 x i64] @ql_"));
    assert!(rendered.contains("call i1 @ql_"));
    assert!(rendered.contains("call { i1 } @ql_"));
    assert!(rendered.contains("insertvalue [3 x i64]"));
    assert!(rendered.contains("getelementptr inbounds { { i64 } }, ptr"));
    assert!(rendered.contains("getelementptr inbounds { i64 }, ptr"));
    assert!(rendered.contains("getelementptr [3 x i64], ptr"));
    assert!(rendered.contains("sub i64 %"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_for_call_root_fixed_shapes() {
    let dir = TestDir::new("ql-driver-llvm-ir-for-call-root-fixed-shapes");
    let source = dir.write(
        "for_call_root_fixed_shapes.ql",
        r#"
struct Payload {
    values: [Int; 2],
}

fn array_values(base: Int) -> [Int; 2] {
    return [base, base]
}

fn tuple_values(base: Int) -> (Int, Int) {
    return (base, base + 1)
}

fn make_payload(base: Int) -> Payload {
    return Payload {
        values: [base, base + 1],
    }
}

fn main() -> Int {
    var total = 0
    for value in array_values(10) {
        total = total + value
    }
    for value in tuple_values(7) {
        total = total + value
    }
    for value in make_payload(3).values {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir.path().join("artifacts/for_call_root_fixed_shapes.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with call-root fixed-shape for should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call [2 x i64] @ql_"));
    assert!(rendered.contains("call { i64, i64 } @ql_"));
    assert!(rendered.contains("call { [2 x i64] } @ql_"));
    assert!(rendered.matches("for_await_setup").count() >= 3);
    assert!(rendered.contains("getelementptr inbounds [2 x i64], ptr"));
    assert!(rendered.contains("getelementptr inbounds { [2 x i64] }, ptr"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_call_root_fixed_shapes() {
    let dir = TestDir::new("ql-driver-llvm-ir-import-alias-call-root-fixed-shapes");
    let source = dir.write(
        "import_alias_call_root_fixed_shapes.ql",
        r#"
use array_values as values
use tuple_values as pairs
use make_payload as payload

struct Payload {
    values: [Int; 2],
}

fn array_values(base: Int) -> [Int; 2] {
    return [base, base]
}

fn tuple_values(base: Int) -> (Int, Int) {
    return (base, base + 1)
}

fn make_payload(base: Int) -> Payload {
    return Payload {
        values: [base, base + 1],
    }
}

fn main() -> Int {
    var total = 0
    for value in values(10) {
        total = total + value
    }
    for value in pairs(7) {
        total = total + value
    }
    for value in payload(3).values {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_call_root_fixed_shapes.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with import-alias call-root fixed-shape for should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call [2 x i64] @ql_"));
    assert!(rendered.contains("call { i64, i64 } @ql_"));
    assert!(rendered.contains("call { [2 x i64] } @ql_"));
    assert!(rendered.matches("for_await_setup").count() >= 3);
    assert!(rendered.contains("getelementptr inbounds [2 x i64], ptr"));
    assert!(rendered.contains("getelementptr inbounds { [2 x i64] }, ptr"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_nested_call_root_fixed_shapes() {
    let dir = TestDir::new("ql-driver-llvm-ir-nested-call-root-fixed-shapes");
    let source = dir.write(
        "nested_call_root_fixed_shapes.ql",
        r#"
struct ArrayPayload {
    values: [Int; 2],
}

struct TuplePayload {
    values: (Int, Int),
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1],
            },
        },
    }
}

fn main() -> Int {
    var total = 0
    for value in array_env(10).payload.values {
        total = total + value
    }
    for value in tuple_env(7).payload.values {
        total = total + value
    }
    for value in deep_env(3).outer.payload.values {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/nested_call_root_fixed_shapes.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with nested call-root fixed-shape for should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call { { [2 x i64] } } @ql_"));
    assert!(rendered.contains("call { { { i64, i64 } } } @ql_"));
    assert!(rendered.contains("call { { { [2 x i64] } } } @ql_"));
    assert!(rendered.matches("for_await_setup").count() >= 3);
    assert!(rendered.contains("getelementptr inbounds { [2 x i64] }, ptr"));
    assert!(rendered.contains("getelementptr inbounds { { [2 x i64] } }, ptr"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_import_alias_nested_call_root_fixed_shapes() {
    let dir = TestDir::new("ql-driver-llvm-ir-import-alias-nested-call-root-fixed-shapes");
    let source = dir.write(
        "import_alias_nested_call_root_fixed_shapes.ql",
        r#"
use array_env as arrays
use tuple_env as tuples
use deep_env as deep

struct ArrayPayload {
    values: [Int; 2],
}

struct TuplePayload {
    values: (Int, Int),
}

struct ArrayEnvelope {
    payload: ArrayPayload,
}

struct TupleEnvelope {
    payload: TuplePayload,
}

struct DeepEnvelope {
    outer: ArrayEnvelope,
}

fn array_env(base: Int) -> ArrayEnvelope {
    return ArrayEnvelope {
        payload: ArrayPayload {
            values: [base, base],
        },
    }
}

fn tuple_env(base: Int) -> TupleEnvelope {
    return TupleEnvelope {
        payload: TuplePayload {
            values: (base, base + 1),
        },
    }
}

fn deep_env(base: Int) -> DeepEnvelope {
    return DeepEnvelope {
        outer: ArrayEnvelope {
            payload: ArrayPayload {
                values: [base, base + 1],
            },
        },
    }
}

fn main() -> Int {
    var total = 0
    for value in arrays(10).payload.values {
        total = total + value
    }
    for value in tuples(7).payload.values {
        total = total + value
    }
    for value in deep(3).outer.payload.values {
        total = total + value
    }
    return total
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/import_alias_nested_call_root_fixed_shapes.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with import-alias nested call-root fixed-shape for should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call { { [2 x i64] } } @ql_"));
    assert!(rendered.contains("call { { { i64, i64 } } } @ql_"));
    assert!(rendered.contains("call { { { [2 x i64] } } } @ql_"));
    assert!(rendered.matches("for_await_setup").count() >= 3);
    assert!(rendered.contains("getelementptr inbounds { [2 x i64] }, ptr"));
    assert!(rendered.contains("getelementptr inbounds { { [2 x i64] } }, ptr"));
    assert!(!rendered.contains("does not support `for` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_static_item_values_in_expressions() {
    let dir = TestDir::new("ql-driver-llvm-ir-static-item-values-in-expressions");
    let source = dir.write(
        "static_item_values_in_expressions.ql",
        r#"
use LIMIT as THRESHOLD
use READY as ENABLED
use LIMITS as VALUES

static LIMIT: Int = 2
static READY: Bool = true
static LIMITS: [Int; 3] = [1, 3, 5]

fn main() -> Int {
    let values = VALUES
    let value = THRESHOLD + values[1]
    if ENABLED {
        return value
    }
    return 0
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/static_item_values_in_expressions.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with static item values in expressions should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("store [3 x i64]"));
    assert!(rendered.contains("getelementptr inbounds [3 x i64], ptr %l1_values, i64 0, i64 1"));
    // A `static` has real global storage, so reading `LIMIT` and `READY` is a
    // load from their globals, not a folded literal. The operands of the sum and
    // of the branch are therefore loaded values, not constant operands.
    assert!(
        rendered.contains("load i64, ptr @ql_static_item_values_in_expressions_0_LIMIT"),
        "reading `LIMIT` should load its global, got:\n{rendered}"
    );
    assert!(
        rendered.contains("load i1, ptr @ql_static_item_values_in_expressions_1_READY"),
        "reading `READY` should load its global, got:\n{rendered}"
    );
    assert!(
        rendered.contains("add i64 %t"),
        "the sum should add two loaded values, got:\n{rendered}"
    );
    assert!(
        rendered.contains("br i1 %t"),
        "the condition should be the loaded bool, got:\n{rendered}"
    );
    assert!(!rendered.contains("does not support item values here"));
    assert!(!rendered.contains("does not support imported value lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_logical_bool_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-logical-bool-guard-match");
    let source = dir.write(
        "logical_bool_guard_match.ql",
        r#"
fn main() -> Int {
    let flag = true
    let enabled = true
    let blocked = false
    return match flag {
        true if enabled && !blocked => 10,
        true if blocked || !enabled => 20,
        true => 30,
        false => 0,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/logical_bool_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with logical bool-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("bb0_match_guard1:"));
    assert!(rendered.contains(" and i1 "));
    assert!(rendered.contains(" or i1 "));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_match_guard_binding_operands() {
    let dir = TestDir::new("ql-driver-llvm-ir-match-guard-binding-operands");
    let source = dir.write(
        "match_guard_binding_operands.ql",
        r#"
fn choose_flag(flag: Bool, enabled: Bool) -> Int {
    return match flag {
        state if state && enabled => 10,
        true => 20,
        false => 0,
    }
}

fn choose_value(value: Int, limit: Int) -> Int {
    return match value {
        current if current > limit => 10,
        _ => 0,
    }
}

fn main() -> Int {
    return choose_flag(true, true) + choose_value(3, 1)
}
"#,
    );
    let output = dir.path().join("artifacts/match_guard_binding_operands.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with match-guard binding operands should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains(" and i1 "));
    assert!(rendered.contains("icmp sgt i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_const_path_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-const-path-match");
    let source = dir.write(
        "const_path_match.ql",
        r#"
use ENABLE as ON
use LIMIT as THRESHOLD

const ENABLE: Bool = true
const LIMIT: Int = 2

fn choose_flag(flag: Bool) -> Int {
    return match flag {
        ON => 10,
        false => 0,
    }
}

fn choose_value(value: Int) -> Int {
    return match value {
        THRESHOLD => 20,
        _ => 0,
    }
}

fn main() -> Int {
    return choose_flag(true) + choose_value(2)
}
"#,
    );
    let output = dir.path().join("artifacts/const_path_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with const path match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("br i1"));
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_static_path_and_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-static-path-and-guard-match");
    let source = dir.write(
        "static_path_and_guard_match.ql",
        r#"
use ENABLE as ON
use LIMIT as THRESHOLD

static ENABLE: Bool = true
static LIMIT: Int = 2
static READY: Bool = LIMIT > 1

fn choose_flag(flag: Bool) -> Int {
    return match flag {
        ON => 10,
        false => 0,
    }
}

fn choose_value(value: Int) -> Int {
    return match value {
        THRESHOLD if READY => 20,
        _ => 0,
    }
}

fn main() -> Int {
    return choose_flag(true) + choose_value(2)
}
"#,
    );
    let output = dir.path().join("artifacts/static_path_and_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with static path and guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("br i1"));
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_computed_bool_const_path_and_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-computed-bool-const-path-and-guard-match");
    let source = dir.write(
        "computed_bool_const_path_and_guard_match.ql",
        r#"
const BASE: Int = 1
const READY: Bool = BASE + 1 == 2
const SKIP: Bool = READY && BASE > 1

fn main() -> Int {
    let flag = true
    return match flag {
        READY if SKIP => 10,
        READY => 20,
        false => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/computed_bool_const_path_and_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with computed Bool const path and guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("br i1"));
    assert!(!rendered.contains("bb0_match_guard0:"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_negative_int_const_path_and_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-negative-int-const-path-and-guard-match");
    let source = dir.write(
        "negative_int_const_path_and_guard_match.ql",
        r#"
use LIMIT as THRESHOLD

const LIMIT: Int = -1

fn main() -> Int {
    let value = 0
    return match value {
        THRESHOLD => 10,
        0 if value > -2 => 20,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/negative_int_const_path_and_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with negative Int const path and guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("icmp eq i64 %t1, -1"));
    assert!(rendered.contains("sub i64 0, 2"));
    assert!(rendered.contains("icmp sgt i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_const_arithmetic_path_and_guard_operands() {
    let dir = TestDir::new("ql-driver-llvm-ir-const-arithmetic-path-and-guard-operands");
    let source = dir.write(
        "const_arithmetic_path_and_guard_operands.ql",
        r#"
const BASE: Int = 1
const LIMIT: Int = BASE + 1

fn main() -> Int {
    let value = 2
    return match value {
        LIMIT if value + BASE == LIMIT + 1 => 10,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/const_arithmetic_path_and_guard_operands.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with const arithmetic path and guard operands should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("icmp eq i64 %t1, 2"));
    assert!(rendered.matches("add i64").count() >= 2);
    assert!(rendered.matches("icmp eq i64").count() >= 2);
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_projected_guard_const_arithmetic_indices() {
    let dir = TestDir::new("ql-driver-llvm-ir-projected-guard-const-arithmetic-indices");
    let source = dir.write(
        "projected_guard_const_arithmetic_indices.ql",
        r#"
const BASE: Int = 1

struct State {
    pair: (Int, Int, Int),
    values: [Int; 3],
}

fn main() -> Int {
    let value = 3
    let state = State {
        pair: (1, 2, 4),
        values: [1, 2, 4],
    }
    return match value {
        3 if state.pair[BASE + 1] == state.values[BASE + 1] => 30,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/projected_guard_const_arithmetic_indices.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with projected guard const arithmetic indices should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("icmp eq i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-match");
    let source = dir.write(
        "integer_match.ql",
        r#"
fn main() -> Int {
    let value = 2
    return match value {
        1 => 10,
        2 => 20,
        _ => 0,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/integer_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with integer match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("icmp eq i64").count(), 2);
    assert!(rendered.contains("bb0_match_dispatch1:"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_dynamic_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-dynamic-guard-match");
    let source = dir.write(
        "integer_dynamic_guard_match.ql",
        r#"
fn choose(value: Int, enabled: Bool) -> Int {
    return match value {
        1 if enabled => 10,
        2 => 20,
        _ => 0,
    }
}

fn main() -> Int {
    return choose(1, false)
}
"#,
    );
    let output = dir.path().join("artifacts/integer_dynamic_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with integer dynamic-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("load i1, ptr %l2_enabled"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_partial_dynamic_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-partial-dynamic-guard-match");
    let source = dir.write(
        "integer_partial_dynamic_guard_match.ql",
        r#"
fn choose(value: Int, enabled: Bool) -> Int {
    return match value {
        1 if enabled => 10,
        2 => 20,
        _ => 0,
    }
}

fn main() -> Int {
    return choose(1, true)
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/integer_partial_dynamic_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with integer partial dynamic-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("load i1, ptr %l2_enabled"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_comparison_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-comparison-guard-match");
    let source = dir.write(
        "integer_comparison_guard_match.ql",
        r#"
use LIMIT as THRESHOLD

const LIMIT: Int = 1

fn main() -> Int {
    let value = 2
    return match value {
        2 if value > THRESHOLD => 20,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/integer_comparison_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with integer comparison-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("icmp sgt i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_projected_integer_comparison_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-projected-integer-comparison-guard-match");
    let source = dir.write(
        "projected_integer_comparison_guard_match.ql",
        r#"
struct Slot {
    value: Int,
}

struct State {
    slot: Slot,
    pair: (Int, Int),
    values: [Int; 2],
}

fn main() -> Int {
    let value = 3
    let state = State {
        slot: Slot { value: 2 },
        pair: (0, 1),
        values: [1, 4],
    }
    return match value {
        3 if state.pair[1] == state.slot.value => 30,
        3 if state.values[0] < state.slot.value => 31,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/projected_integer_comparison_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with projected integer comparison-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(rendered.contains("bb0_match_guard1:"));
    assert!(rendered.contains("icmp slt i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_const_projected_integer_comparison_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-const-projected-integer-comparison-guard-match");
    let source = dir.write(
        "const_projected_integer_comparison_guard_match.ql",
        r#"
use STATE as CURRENT

struct Slot {
    value: Int,
}

struct State {
    slot: Slot,
    pair: (Int, Int),
    limits: [Int; 2],
}

const STATE: State = State {
    slot: Slot { value: 2 },
    pair: (0, 2),
    limits: [1, 4],
}

fn main() -> Int {
    let value = 3
    return match value {
        3 if CURRENT.pair[1] == CURRENT.slot.value => 30,
        3 if CURRENT.limits[0] < CURRENT.slot.value => 31,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/const_projected_integer_comparison_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with const projected integer comparison-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(!rendered.contains("bb0_match_guard0:"));
    assert!(!rendered.contains("bb0_match_guard1:"));
    assert_eq!(rendered.matches("icmp eq i64").count(), 2);
    assert!(!rendered.contains("getelementptr inbounds { { i64 }, { i64, i64 }, [2 x i64] }"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_static_projected_integer_comparison_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-static-projected-integer-comparison-guard-match");
    let source = dir.write(
        "static_projected_integer_comparison_guard_match.ql",
        r#"
use STATE as CURRENT

struct Slot {
    value: Int,
}

struct State {
    slot: Slot,
    pair: (Int, Int),
    limits: [Int; 2],
}

static STATE: State = State {
    slot: Slot { value: 2 },
    pair: (0, 2),
    limits: [1, 4],
}

fn main() -> Int {
    let value = 3
    return match value {
        3 if CURRENT.pair[1] == CURRENT.slot.value => 30,
        3 if CURRENT.limits[0] < CURRENT.slot.value => 31,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/static_projected_integer_comparison_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options).expect(
        "llvm-ir build with static projected integer comparison-guard match should succeed",
    );
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(!rendered.contains("bb0_match_guard0:"));
    assert!(!rendered.contains("bb0_match_guard1:"));
    assert_eq!(rendered.matches("icmp eq i64").count(), 2);
    assert!(!rendered.contains("getelementptr inbounds { { i64 }, { i64, i64 }, [2 x i64] }"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_negated_bool_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-negated-bool-guard-match");
    let source = dir.write(
        "negated_bool_guard_match.ql",
        r#"
use STATE as CURRENT

struct Slot {
    ready: Bool,
}

struct State {
    slot: Slot,
    flags: [Bool; 2],
}

const STATE: State = State {
    slot: Slot { ready: false },
    flags: [true, false],
}

fn main() -> Int {
    let value = 3
    let state = State {
        slot: Slot { ready: false },
        flags: [true, false],
    }
    let open = !state.slot.ready
    return match value {
        1 if !false => 10,
        2 if !CURRENT.flags[1] => 20,
        3 if !(open == CURRENT.slot.ready) => 30,
        _ => 0,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/negated_bool_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with negated bool guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("match_guard"));
    assert_eq!(rendered.matches("xor i1").count(), 2);
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_dynamic_guard_catch_all_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-dynamic-guard-catch-all-match");
    let source = dir.write(
        "integer_dynamic_guard_catch_all_match.ql",
        r#"
fn main() -> Int {
    let value = 3
    let enabled = true
    return match value {
        1 => 10,
        other if enabled => other,
        _ => 0,
    }
}
"#,
    );
    let output = dir
        .path()
        .join("artifacts/integer_dynamic_guard_catch_all_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with integer dynamic guarded catch-all match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("bb0_match_guard1:"));
    assert!(rendered.contains("_other = alloca i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_integer_match_binding() {
    let dir = TestDir::new("ql-driver-llvm-ir-integer-match-binding");
    let source = dir.write(
        "integer_match_binding.ql",
        r#"
fn main() -> Int {
    let value = 2
    return match value {
        1 => 10,
        other => other,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/integer_match_binding.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with integer binding catch-all match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(rendered.contains("%l4_other = alloca i64"));
    assert!(rendered.contains("load i64, ptr %l4_other"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_string_literal_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-string-literal-match");
    let source = dir.write(
        "string_literal_match.ql",
        r#"
fn choose(value: String, ready: Bool) -> Int {
    return match value {
        "alpha" if ready => 10,
        "beta" => 20,
        other => 0,
    }
}

fn main() -> Int {
    return choose("beta", false)
}
"#,
    );
    let output = dir.path().join("artifacts/string_literal_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with string literal match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("call i32 @memcmp").count(), 2);
    assert!(rendered.contains("alloca { ptr, i64 }"));
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_string_path_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-string-path-match");
    let source = dir.write(
        "string_path_match.ql",
        r#"
const ALPHA: String = "alpha"
static BETA: String = "beta"

fn choose(value: String, ready: Bool) -> Int {
    return match value {
        ALPHA if ready => 10,
        BETA => 20,
        other => 0,
    }
}

fn main() -> Int {
    return choose("beta", false)
}
"#,
    );
    let output = dir.path().join("artifacts/string_path_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with string path match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("call i32 @memcmp").count(), 2);
    assert!(rendered.contains("alloca { ptr, i64 }"));
    assert!(rendered.contains("bb0_match_guard0:"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_literal_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-literal-guard-match");
    let source = dir.write(
        "literal_guard_match.ql",
        r#"
fn main() -> Int {
    let value = 2
    return match value {
        1 if false => 10,
        2 if true => 20,
        other if true => other,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/literal_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with literal-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(rendered.contains("%l4_other = alloca i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_const_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-const-guard-match");
    let source = dir.write(
        "const_guard_match.ql",
        r#"
const ENABLE: Bool = true
const DISABLE: Bool = false

fn main() -> Int {
    let value = 2
    return match value {
        1 if DISABLE => 10,
        2 if ENABLE => 20,
        other if ENABLE => other,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/const_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact =
        build_file(&source, &options).expect("llvm-ir build with const-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(rendered.contains("%l4_other = alloca i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_writes_llvm_ir_with_alias_const_guard_match() {
    let dir = TestDir::new("ql-driver-llvm-ir-alias-const-guard-match");
    let source = dir.write(
        "alias_const_guard_match.ql",
        r#"
use ENABLE as ON
use DISABLE as OFF

const ENABLE: Bool = true
const DISABLE: Bool = false

fn main() -> Int {
    let value = 2
    return match value {
        1 if OFF => 10,
        2 if ON => 20,
        other if ON => other,
    }
}
"#,
    );
    let output = dir.path().join("artifacts/alias_const_guard_match.ll");
    let options = BuildOptions {
        emit: BuildEmit::LlvmIr,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: None,
        toolchain: ToolchainOptions::default(),
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let artifact = build_file(&source, &options)
        .expect("llvm-ir build with alias const-guard match should succeed");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert_eq!(rendered.matches("icmp eq i64").count(), 1);
    assert!(rendered.contains("%l4_other = alloca i64"));
    assert!(!rendered.contains("does not support `match` lowering yet"));
}

#[test]
fn build_file_surfaces_for_lowering_diagnostics() {
    let dir = TestDir::new("ql-driver-for-unsupported");
    let source = dir.write(
        "for_main.ql",
        r#"
fn main() -> Int {
    for value in [] {
        break
    }
    return 0
}
"#,
    );

    let error = build_file(&source, &BuildOptions::default()).expect_err("build should fail");
    let diagnostics = error
        .diagnostics()
        .expect("for codegen rejection should return diagnostics");

    assert!(diagnostics.iter().any(|diagnostic| {
        diagnostic.message == "LLVM IR backend foundation does not support `for` lowering yet"
    }));
    assert!(diagnostics.iter().all(|diagnostic| {
        !diagnostic
            .message
            .contains("could not resolve LLVM type for local")
            && !diagnostic
                .message
                .contains("could not infer LLVM type for MIR local")
    }));
}

#[test]
fn build_file_writes_llvm_ir_with_direct_cleanup_call() {
    let dir = TestDir::new("ql-driver-cleanup-unsupported");
    let source = dir.write(
        "cleanup_main.ql",
        r#"
extern "c" fn first()

fn main() -> Int {
    defer first()
    return 0
}
"#,
    );
    let output = dir.path().join("artifacts/cleanup_main.ll");
    let artifact = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::LlvmIr,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect("direct cleanup lowering should emit LLVM IR");
    let rendered = fs::read_to_string(&artifact.path).expect("read generated LLVM IR");

    assert_eq!(artifact.path, output);
    assert!(rendered.contains("call void @first()"));
    assert!(!rendered.contains("does not support cleanup lowering yet"));
}

#[test]
fn build_file_rejects_dynamic_libraries_without_public_extern_c_exports() {
    let dir = TestDir::new("ql-driver-dylib-no-exports");
    let source = dir.write(
        "library.ql",
        r#"
fn add_one(value: Int) -> Int {
    return value + 1
}
"#,
    );

    let error = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::DynamicLibrary,
            profile: BuildProfile::Debug,
            output: None,
            c_header: None,
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect_err("dynamic library build should require a public extern export");

    match error {
        BuildError::InvalidInput(message) => {
            assert!(message.contains(
                "requires at least one public top-level `extern \"c\"` function definition"
            ))
        }
        other => panic!("expected invalid input error, got {other:?}"),
    }
}

#[test]
fn build_file_rejects_c_header_sidecars_for_non_library_emits() {
    let dir = TestDir::new("ql-driver-header-non-library");
    let source = dir.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );

    let error = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::Executable,
            profile: BuildProfile::Debug,
            output: None,
            c_header: Some(BuildCHeaderOptions::default()),
            toolchain: ToolchainOptions::default(),
            module_identity: None,
            keep_codegen: false,
            frontend: Default::default(),
        },
    )
    .expect_err("header sidecars should be rejected for executables");

    match error {
        BuildError::InvalidInput(message) => assert!(
            message.contains("only supports `dylib` and `staticlib`"),
            "unexpected invalid input message: {message}"
        ),
        other => panic!("expected invalid input error, got {other:?}"),
    }
}

#[test]
fn build_file_removes_library_artifact_when_header_generation_fails() {
    let dir = TestDir::new("ql-driver-header-build-fail");
    let source = dir.write(
        "unsupported.ql",
        r#"
extern "c" pub fn q_print(value: Int) -> Void {
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/unsupported.lib"
    } else {
        "artifacts/libunsupported.a"
    });
    let header = dir.path().join("artifacts/unsupported.h");
    let options = BuildOptions {
        emit: BuildEmit::StaticLibrary,
        profile: BuildProfile::Debug,
        output: Some(output.clone()),
        c_header: Some(BuildCHeaderOptions {
            output: Some(header.clone()),
            surface: CHeaderSurface::Imports,
        }),
        toolchain: ToolchainOptions {
            clang: Some(mock_success_invocation(&dir)),
            archiver: Some(mock_success_archiver_invocation(&dir)),
            ..ToolchainOptions::default()
        },
        module_identity: None,
        keep_codegen: false,
        frontend: Default::default(),
    };

    let error = build_file(&source, &options)
        .expect_err("missing import surface should fail the sidecar build");
    match error {
        BuildError::InvalidInput(message) => assert!(
            message.contains("does not define any imported `extern \"c\"` function declarations"),
            "unexpected invalid input message: {message}"
        ),
        other => panic!("expected invalid input error, got {other:?}"),
    }
    assert!(
        !output.exists(),
        "library artifact should be removed when sidecar generation fails"
    );
    assert!(
        !header.exists(),
        "header artifact should not be left behind on failure"
    );
}

#[test]
fn build_file_rejects_header_output_path_equal_to_primary_artifact() {
    let dir = TestDir::new("ql-driver-header-output-collision");
    let source = dir.write(
        "ffi_export.ql",
        r#"
extern "c" pub fn q_add(left: Int, right: Int) -> Int {
    return left + right
}
"#,
    );
    let output = dir.path().join(if cfg!(windows) {
        "artifacts/ffi_export.dll"
    } else if cfg!(target_os = "macos") {
        "artifacts/libffi_export.dylib"
    } else {
        "artifacts/libffi_export.so"
    });

    let error = build_file(
        &source,
        &BuildOptions {
            emit: BuildEmit::DynamicLibrary,
            profile: BuildProfile::Debug,
            output: Some(output.clone()),
            c_header: Some(BuildCHeaderOptions {
                output: Some(output.clone()),
                surface: CHeaderSurface::Exports,
            }),
            toolchain: ToolchainOptions {
                clang: Some(mock_dynamic_library_invocation(&dir, &["q_add"])),
                ..ToolchainOptions::default()
            },
            module_identity: None,
            keep_codegen: false,
        },
    )
    .expect_err("header output path collisions should be rejected");

    match error {
        BuildError::InvalidInput(message) => assert!(
            message.contains("must differ from the primary artifact output"),
            "unexpected invalid input message: {message}"
        ),
        other => panic!("expected invalid input error, got {other:?}"),
    }
}

fn mock_success_invocation(dir: &TestDir) -> ProgramInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-clang-success.ps1",
            r#"
$ErrorActionPreference = 'Stop'
$out = $null
$isCompile = $false
$isAssembly = $false
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -eq '-S') {
        $isAssembly = $true
    }
    if ($args[$i] -eq '-c') {
        $isCompile = $true
    }
    if ($args[$i] -eq '-o') {
        $out = $args[$i + 1]
    }
}
if ($null -eq $out) {
    Write-Error "missing -o"
    exit 1
}
$isShared = $false
foreach ($arg in $args) {
    if ($arg -eq '-shared' -or $arg -eq '-dynamiclib') {
        $isShared = $true
    }
}
if ($isAssembly) {
    Set-Content -Path $out -NoNewline -Value "mock-assembly"
} elseif ($isCompile) {
    Set-Content -Path $out -NoNewline -Value "mock-object"
} elseif ($isShared) {
    Set-Content -Path $out -NoNewline -Value "mock-dylib"
} else {
    Set-Content -Path $out -NoNewline -Value "mock-executable"
}
"#,
        );
        ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            script.display().to_string(),
        ])
    } else {
        let script = dir.write(
            "mock-clang-success.sh",
            r#"out=""
is_compile=0
is_assembly=0
is_shared=0
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-S" ]; then
    is_assembly=1
    shift
    continue
  fi
  if [ "$1" = "-c" ]; then
    is_compile=1
    shift
    continue
  fi
  if [ "$1" = "-shared" ] || [ "$1" = "-dynamiclib" ]; then
    is_shared=1
    shift
    continue
  fi
  if [ "$1" = "-o" ]; then
    out="$2"
    shift 2
    continue
  fi
  shift
done
if [ "$is_assembly" -eq 1 ]; then
  printf 'mock-assembly' > "$out"
elif [ "$is_compile" -eq 1 ]; then
  printf 'mock-object' > "$out"
elif [ "$is_shared" -eq 1 ]; then
  printf 'mock-dylib' > "$out"
else
  printf 'mock-executable' > "$out"
fi
"#,
        );
        ProgramInvocation::new("/bin/sh").with_args_prefix(vec![script.display().to_string()])
    }
}

fn mock_success_archiver_invocation(dir: &TestDir) -> ArchiverInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-archiver-success.ps1",
            r#"
$ErrorActionPreference = 'Stop'
$out = $null
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -like '/OUT:*') {
        $out = $args[$i].Substring(5)
    }
}
if ($null -eq $out) {
    Write-Error "missing /OUT"
    exit 1
}
Set-Content -Path $out -NoNewline -Value "mock-staticlib"
"#,
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
                "-ExecutionPolicy".to_owned(),
                "Bypass".to_owned(),
                "-File".to_owned(),
                script.display().to_string(),
            ]),
            flavor: ArchiverFlavor::Lib,
        }
    } else {
        let script = dir.write(
            "mock-archiver-success.sh",
            r#"out="$2"
printf 'mock-staticlib' > "$out"
"#,
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("/bin/sh")
                .with_args_prefix(vec![script.display().to_string()]),
            flavor: ArchiverFlavor::Ar,
        }
    }
}

fn mock_append_archiver_invocation(dir: &TestDir) -> ArchiverInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-archiver-append.ps1",
            r#"
$ErrorActionPreference = 'Stop'
$out = $null
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -like '/OUT:*') {
        $out = $args[$i].Substring(5)
    }
}
if ($null -eq $out) {
    Write-Error "missing /OUT"
    exit 1
}
Add-Content -Path $out -NoNewline -Value "fresh-staticlib"
"#,
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
                "-ExecutionPolicy".to_owned(),
                "Bypass".to_owned(),
                "-File".to_owned(),
                script.display().to_string(),
            ]),
            flavor: ArchiverFlavor::Lib,
        }
    } else {
        let script = dir.write(
            "mock-archiver-append.sh",
            r#"out="$2"
printf 'fresh-staticlib' >> "$out"
"#,
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("/bin/sh")
                .with_args_prefix(vec![script.display().to_string()]),
            flavor: ArchiverFlavor::Ar,
        }
    }
}

fn mock_failure_invocation(dir: &TestDir) -> ProgramInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-clang-fail.ps1",
            "Write-Error \"mock clang failure\"\nexit 9\n",
        );
        ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            script.display().to_string(),
        ])
    } else {
        let script = dir.write(
            "mock-clang-fail.sh",
            "echo 'mock clang failure' 1>&2\nexit 9\n",
        );
        ProgramInvocation::new("/bin/sh").with_args_prefix(vec![script.display().to_string()])
    }
}

fn mock_archive_failure_invocation(dir: &TestDir) -> ArchiverInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-archiver-fail.ps1",
            "Write-Error \"mock archive failure\"\nexit 8\n",
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
                "-ExecutionPolicy".to_owned(),
                "Bypass".to_owned(),
                "-File".to_owned(),
                script.display().to_string(),
            ]),
            flavor: ArchiverFlavor::Lib,
        }
    } else {
        let script = dir.write(
            "mock-archiver-fail.sh",
            "echo 'mock archive failure' 1>&2\nexit 8\n",
        );
        ArchiverInvocation {
            program: ProgramInvocation::new("/bin/sh")
                .with_args_prefix(vec![script.display().to_string()]),
            flavor: ArchiverFlavor::Ar,
        }
    }
}

fn mock_link_failure_invocation(dir: &TestDir) -> ProgramInvocation {
    if cfg!(windows) {
        let script = dir.write(
            "mock-clang-link-fail.ps1",
            r#"
$ErrorActionPreference = 'Stop'
$out = $null
$isCompile = $false
for ($i = 0; $i -lt $args.Count; $i++) {
    if ($args[$i] -eq '-c') {
        $isCompile = $true
    }
    if ($args[$i] -eq '-o') {
        $out = $args[$i + 1]
    }
}
if ($null -eq $out) {
    Write-Error "missing -o"
    exit 1
}
if ($isCompile) {
    Set-Content -Path $out -NoNewline -Value "mock-object"
    exit 0
}
Write-Error "mock link failure"
exit 7
"#,
        );
        ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            script.display().to_string(),
        ])
    } else {
        let script = dir.write(
            "mock-clang-link-fail.sh",
            r#"out=""
is_compile=0
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-c" ]; then
    is_compile=1
    shift
    continue
  fi
  if [ "$1" = "-o" ]; then
    out="$2"
    shift 2
    continue
  fi
  shift
done
if [ "$is_compile" -eq 1 ]; then
  printf 'mock-object' > "$out"
  exit 0
fi
echo 'mock link failure' 1>&2
exit 7
"#,
        );
        ProgramInvocation::new("/bin/sh").with_args_prefix(vec![script.display().to_string()])
    }
}

fn mock_dynamic_library_invocation(dir: &TestDir, expected_exports: &[&str]) -> ProgramInvocation {
    if cfg!(windows) {
        let expected_exports = expected_exports
            .iter()
            .map(|symbol| format!("'{symbol}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let script = dir.write(
            "mock-clang-dylib-success.ps1",
            &format!(
                r#"
$ErrorActionPreference = 'Stop'
$expectedExports = @({expected_exports})
$out = $null
$isCompile = $false
$isShared = $false
$seenExports = @()
for ($i = 0; $i -lt $args.Count; $i++) {{
    if ($args[$i] -eq '-c') {{
        $isCompile = $true
    }}
    if ($args[$i] -eq '-shared' -or $args[$i] -eq '-dynamiclib') {{
        $isShared = $true
    }}
    if ($args[$i] -eq '-o') {{
        $out = $args[$i + 1]
    }}
    if ($args[$i] -like '/EXPORT:*') {{
        $seenExports += $args[$i].Substring('/EXPORT:'.Length)
    }}
    if ($args[$i] -like '*.def') {{
        foreach ($line in (Get-Content -Path $args[$i])) {{
            $trimmed = $line.Trim()
            if ($trimmed -ne '' -and $trimmed -ne 'EXPORTS') {{
                $seenExports += $trimmed
            }}
        }}
    }}
}}
if ($null -eq $out) {{
    Write-Error "missing -o"
    exit 1
}}
if ($isCompile) {{
    Set-Content -Path $out -NoNewline -Value "mock-object"
    exit 0
}}
if (-not $isShared) {{
    Write-Error "expected shared library link"
    exit 1
}}
foreach ($expected in $expectedExports) {{
    if (-not ($seenExports -contains $expected)) {{
        Write-Error "missing $expected"
        exit 1
    }}
}}
Set-Content -Path $out -NoNewline -Value "mock-dylib"
"#
            ),
        );
        ProgramInvocation::new("powershell.exe").with_args_prefix(vec![
            "-ExecutionPolicy".to_owned(),
            "Bypass".to_owned(),
            "-File".to_owned(),
            script.display().to_string(),
        ])
    } else {
        let script = dir.write(
            "mock-clang-dylib-success.sh",
            r#"out=""
is_compile=0
is_shared=0
seen_exports=""
while [ "$#" -gt 0 ]; do
  if [ "$1" = "-c" ]; then
    is_compile=1
    shift
    continue
  fi
  if [ "$1" = "-shared" ] || [ "$1" = "-dynamiclib" ]; then
    is_shared=1
    shift
    continue
  fi
  if [ "$1" = "-o" ]; then
    out="$2"
    shift 2
    continue
  fi
  case "$1" in
    /EXPORT:*)
      seen_exports="$seen_exports ${1#/EXPORT:}"
      ;;
    *.def)
      seen_exports="$seen_exports $(grep -v '^EXPORTS' "$1" | tr -d '\r')"
      ;;
  esac
  shift
done
if [ "$out" = "" ]; then
  echo "missing -o" 1>&2
  exit 1
fi
if [ "$is_compile" -eq 1 ]; then
  printf 'mock-object' > "$out"
elif [ "$is_shared" -eq 1 ]; then
  printf 'mock-dylib' > "$out"
else
  printf 'mock-executable' > "$out"
fi
"#,
        );
        ProgramInvocation::new("/bin/sh").with_args_prefix(vec![script.display().to_string()])
    }
}
