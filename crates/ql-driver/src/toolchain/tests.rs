use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{
    ArchiverFlavor, WindowsDynamicLibraryExportStyle, WindowsToolchainRoots,
    archiver_flavor_from_override, dynamic_library_export_definition_path,
    executable_link_arguments, find_program_in_directories, missing_archiver_error,
    missing_clang_hint, render_module_definition_exports,
    windows_export_style_from_program_path, windows_export_style_from_target_triple,
    windows_llvm_bin_dirs_from_roots,
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}-{unique}"));
        fs::create_dir_all(&path).expect("create temporary toolchain test directory");
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn archiver_override_style_can_force_lib_flavor_for_wrappers() {
    assert_eq!(
        archiver_flavor_from_override(Path::new("C:/tmp/mock-archiver.cmd"), Some("lib")),
        ArchiverFlavor::Lib
    );
}

#[test]
fn archiver_override_style_can_force_ar_flavor_for_wrappers() {
    assert_eq!(
        archiver_flavor_from_override(Path::new("C:/tmp/mock-archiver.cmd"), Some("ar")),
        ArchiverFlavor::Ar
    );
}

#[test]
fn archiver_override_falls_back_to_program_name_inference() {
    assert_eq!(
        archiver_flavor_from_override(Path::new("C:/LLVM/bin/llvm-lib.exe"), None),
        ArchiverFlavor::Lib
    );
    assert_eq!(
        archiver_flavor_from_override(Path::new("C:/LLVM/bin/llvm-ar.exe"), None),
        ArchiverFlavor::Ar
    );
}

#[test]
fn find_program_in_directories_returns_matching_candidate() {
    let temp = TempDir::new("ql-driver-toolchain-find");
    let bin = temp.path.join("bin");
    fs::create_dir_all(&bin).expect("create fake bin dir");
    let clang = bin.join("clang.cmd");
    fs::write(&clang, "@echo off\r\n").expect("write fake clang wrapper");

    let found = find_program_in_directories(&["clang.exe", "clang.cmd"], &[bin]);

    assert_eq!(found, Some(clang));
}

#[test]
fn windows_llvm_bin_dirs_cover_common_install_roots_without_duplicates() {
    let roots = WindowsToolchainRoots {
        scoop: Some(PathBuf::from("C:/Scoop")),
        user_profile: Some(PathBuf::from("C:/Users/alice")),
        local_appdata: Some(PathBuf::from("C:/Users/alice/AppData/Local")),
        program_files: Some(PathBuf::from("C:/Program Files")),
        program_files_x86: Some(PathBuf::from("C:/Program Files (x86)")),
    };

    let dirs = windows_llvm_bin_dirs_from_roots(&roots);

    assert!(dirs.contains(&PathBuf::from("C:/Scoop/apps/llvm/current/bin")));
    assert!(dirs.contains(&PathBuf::from("C:/Users/alice/scoop/apps/llvm/current/bin")));
    assert!(dirs.contains(&PathBuf::from(
        "C:/Users/alice/AppData/Local/Programs/LLVM/bin"
    )));
    assert!(dirs.contains(&PathBuf::from("C:/Program Files/LLVM/bin")));
    assert!(dirs.contains(&PathBuf::from("C:/Program Files (x86)/LLVM/bin")));
    assert_eq!(dirs.len(), 5);
}

#[cfg(windows)]
#[test]
fn missing_clang_hint_mentions_windows_candidates() {
    let hint = missing_clang_hint();

    assert!(hint.contains("QLANG_CLANG"));
    assert!(hint.contains("Scoop users can install LLVM with `scoop install llvm`"));
    assert!(hint.contains("clang.exe"));
}

#[cfg(windows)]
#[test]
fn missing_archiver_hint_mentions_windows_candidates() {
    let error = missing_archiver_error();
    let rendered = error.to_string();

    assert!(rendered.contains("QLANG_AR"));
    assert!(rendered.contains("QLANG_AR_STYLE=lib|ar"));
    assert!(rendered.contains("llvm-lib.exe") || rendered.contains("llvm-ar.exe"));
}

#[test]
fn windows_export_style_from_target_triple_picks_mingw_for_gnu_triples() {
    assert_eq!(
        windows_export_style_from_target_triple("x86_64-w64-windows-gnu"),
        Some(WindowsDynamicLibraryExportStyle::MinGw)
    );
    assert_eq!(
        windows_export_style_from_target_triple("i686-w64-mingw32"),
        Some(WindowsDynamicLibraryExportStyle::MinGw)
    );
    assert_eq!(
        windows_export_style_from_target_triple("x86_64-w64-cygwin"),
        Some(WindowsDynamicLibraryExportStyle::MinGw)
    );
}

#[test]
fn windows_export_style_from_target_triple_picks_msvc_for_msvc_triples() {
    assert_eq!(
        windows_export_style_from_target_triple("x86_64-pc-windows-msvc"),
        Some(WindowsDynamicLibraryExportStyle::Msvc)
    );
    assert_eq!(
        windows_export_style_from_target_triple("aarch64-pc-windows-msvc"),
        Some(WindowsDynamicLibraryExportStyle::Msvc)
    );
}

#[test]
fn windows_export_style_from_target_triple_ignores_non_windows_triples() {
    assert_eq!(
        windows_export_style_from_target_triple("x86_64-unknown-linux-gnu"),
        None
    );
    assert_eq!(
        windows_export_style_from_target_triple("aarch64-apple-darwin"),
        None
    );
    assert_eq!(windows_export_style_from_target_triple(""), None);
}

#[test]
fn windows_export_style_from_program_path_detects_mingw_installs() {
    assert_eq!(
        windows_export_style_from_program_path(Path::new("C:/Program Files/mingw64/bin/clang.exe")),
        WindowsDynamicLibraryExportStyle::MinGw
    );
    assert_eq!(
        windows_export_style_from_program_path(Path::new("C:/msys64/usr/bin/clang.exe")),
        WindowsDynamicLibraryExportStyle::MinGw
    );
    assert_eq!(
        windows_export_style_from_program_path(Path::new("C:/LLVM/bin/clang.exe")),
        WindowsDynamicLibraryExportStyle::Msvc
    );
}

#[test]
fn dynamic_library_export_definition_path_sits_next_to_the_output() {
    let path = dynamic_library_export_definition_path(Path::new("artifacts/ffi_export.dll"));

    assert_eq!(path, PathBuf::from("artifacts/ffi_export.export.def"));
}

#[test]
fn render_module_definition_exports_lists_every_symbol() {
    let rendered = render_module_definition_exports(&["q_add".to_owned(), "q_scale".to_owned()]);

    assert_eq!(rendered, "EXPORTS\nq_add\nq_scale\n");
}

#[test]
fn executable_link_arguments_without_link_args_keeps_existing_link_command() {
    let args = executable_link_arguments(
        Path::new("build/app.obj"),
        Path::new("build/app.exe"),
        &[],
        &[],
    );

    assert_eq!(
        args,
        vec![
            "build/app.obj".to_owned(),
            "-o".to_owned(),
            "build/app.exe".to_owned(),
        ]
    );
}

#[test]
fn executable_link_arguments_forward_link_args_verbatim_through_xlinker() {
    let args = executable_link_arguments(
        Path::new("build/app.obj"),
        Path::new("build/app.exe"),
        &[],
        &["/STACK:8388608".to_owned(), "--stack=4194304".to_owned()],
    );

    assert_eq!(
        args,
        vec![
            "build/app.obj".to_owned(),
            "-Xlinker".to_owned(),
            "/STACK:8388608".to_owned(),
            "-Xlinker".to_owned(),
            "--stack=4194304".to_owned(),
            "-o".to_owned(),
            "build/app.exe".to_owned(),
        ]
    );
}

#[test]
fn executable_link_arguments_keep_clang_forwarding_form_as_is() {
    let args = executable_link_arguments(
        Path::new("build/app.obj"),
        Path::new("build/app.exe"),
        &[],
        &["-Wl,--stack,8388608".to_owned()],
    );

    assert_eq!(
        args,
        vec![
            "build/app.obj".to_owned(),
            "-Wl,--stack,8388608".to_owned(),
            "-o".to_owned(),
            "build/app.exe".to_owned(),
        ]
    );
}

#[test]
fn executable_link_arguments_place_link_args_after_inputs_and_before_output() {
    let args = executable_link_arguments(
        Path::new("build/app.obj"),
        Path::new("build/app.exe"),
        &[PathBuf::from("build/ql_runtime.lib")],
        &["/STACK:8388608".to_owned()],
    );

    let input_index = args
        .iter()
        .position(|arg| arg == "build/ql_runtime.lib")
        .expect("additional link input should be present");
    let xlinker_index = args
        .iter()
        .position(|arg| arg == "-Xlinker")
        .expect("link arg should be forwarded through -Xlinker");
    let output_index = args
        .iter()
        .position(|arg| arg == "-o")
        .expect("output flag should be present");

    assert!(input_index < xlinker_index);
    assert!(xlinker_index + 1 < output_index);
    assert_eq!(args[xlinker_index + 1], "/STACK:8388608");
    assert_eq!(args.last().map(String::as_str), Some("build/app.exe"));

    if cfg!(windows) {
        let last_platform_library_index = args
            .iter()
            .position(|arg| arg == "-lshell32")
            .expect("windows platform libraries should be present for external inputs");
        assert!(last_platform_library_index < xlinker_index);
    }
}