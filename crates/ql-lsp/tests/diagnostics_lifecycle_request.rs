mod common;

use common::request::{
    TempDir, did_change_via_request, did_close_via_request, did_open_via_request,
    initialize_service, initialize_service_with_workspace_roots, next_publish_diagnostics,
};
use common::stdlib_real::{real_stdlib_source_path, write_real_stdlib_workspace};
use ql_lsp::Backend;
use tower_lsp::LspService;
use tower_lsp::lsp_types::{DiagnosticSeverity, NumberOrString, Url};

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_follow_open_change_and_close_lifecycle() {
    let temp = TempDir::new("ql-lsp-diagnostics-lifecycle-request");
    let source_path = temp.write(
        "sample.ql",
        r#"
fn main() -> Int {
    return 1
}
"#,
    );
    let uri = Url::from_file_path(&source_path).expect("source path should convert to URI");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service(&mut service).await;

    did_open_via_request(
        &mut service,
        uri.clone(),
        std::fs::read_to_string(&source_path).expect("source should read"),
    )
    .await;
    let open_diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(open_diagnostics.uri, uri);
    assert!(
        open_diagnostics.diagnostics.is_empty(),
        "valid source should publish an empty diagnostics list"
    );

    did_change_via_request(&mut service, uri.clone(), 2, "fn main( {\n".to_owned()).await;
    let change_diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(change_diagnostics.uri, uri);
    assert!(
        change_diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expected parameter name")),
        "parse-error source should publish parser diagnostics: {change_diagnostics:#?}",
    );

    did_close_via_request(&mut service, uri.clone()).await;
    let close_diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(close_diagnostics.uri, uri);
    assert!(
        close_diagnostics.diagnostics.is_empty(),
        "closing the document should clear diagnostics"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_include_package_interface_errors_for_clean_sources() {
    let temp = TempDir::new("ql-lsp-diagnostics-package-interface-request");
    let source_path = temp.write(
        "workspace/app/src/lib.ql",
        r#"
package demo.app

pub fn main() -> Int {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "workspace/dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "workspace/dep/src/lib.ql",
        r#"
package demo.dep

pub fn exported() -> Int {
    return 1
}
"#,
    );

    let uri = Url::from_file_path(&source_path).expect("source path should convert to URI");
    let source = std::fs::read_to_string(&source_path).expect("source should read");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service(&mut service).await;

    did_open_via_request(&mut service, uri.clone(), source).await;
    let open_diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(open_diagnostics.uri, uri);
    assert_eq!(
        open_diagnostics.diagnostics.len(),
        1,
        "clean package source should publish package preflight diagnostics: {open_diagnostics:#?}",
    );
    let diagnostic = &open_diagnostics.diagnostics[0];
    assert_eq!(diagnostic.severity, Some(DiagnosticSeverity::ERROR));
    assert_eq!(
        diagnostic.code,
        Some(NumberOrString::String(
            "package-interface-not-found".to_owned()
        ))
    );
    assert!(
        diagnostic
            .message
            .contains("referenced package `dep` is missing interface artifact"),
        "missing interface package diagnostic should be reported: {diagnostic:#?}",
    );

    did_change_via_request(&mut service, uri.clone(), 2, "fn main( {\n".to_owned()).await;
    let change_diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(change_diagnostics.uri, uri);
    assert!(
        change_diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expected parameter name")),
        "parse-error buffer should keep parser diagnostics: {change_diagnostics:#?}",
    );
    assert!(
        change_diagnostics
            .diagnostics
            .iter()
            .all(|diagnostic| { !diagnostic.message.contains("missing interface artifact") }),
        "package preflight diagnostics should not mask current buffer parser diagnostics",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_prefer_current_source_semantic_errors_over_package_preflight() {
    let temp = TempDir::new("ql-lsp-diagnostics-current-semantic-before-package");
    let source_path = temp.write(
        "workspace/app/src/lib.ql",
        r#"
package demo.app

pub fn main() -> Int {
    return missing
}
"#,
    );
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"

[dependencies]
dep = "../dep"
"#,
    );
    temp.write(
        "workspace/dep/qlang.toml",
        r#"
[package]
name = "dep"
"#,
    );
    temp.write(
        "workspace/dep/src/lib.ql",
        r#"
package demo.dep

pub fn exported() -> Int {
    return 1
}
"#,
    );

    let uri = Url::from_file_path(&source_path).expect("source path should convert to URI");
    let source = std::fs::read_to_string(&source_path).expect("source should read");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service(&mut service).await;

    did_open_via_request(&mut service, uri.clone(), source).await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, uri);
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unresolved value `missing`")),
        "current source semantic diagnostics should be published first: {diagnostics:#?}",
    );
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .all(|diagnostic| { !diagnostic.message.contains("missing interface artifact") }),
        "package preflight diagnostics should not mask current source semantic diagnostics",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_do_not_publish_stale_disk_source_errors_for_clean_open_buffer() {
    let temp = TempDir::new("ql-lsp-diagnostics-clean-open-buffer-before-disk");
    let source_path = temp.write(
        "workspace/app/src/lib.ql",
        r#"
package demo.app

pub fn main( {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );
    let open_source = r#"
package demo.app

pub fn main() -> Int {
    return 1
}
"#;

    let uri = Url::from_file_path(&source_path).expect("source path should convert to URI");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service(&mut service).await;

    did_open_via_request(&mut service, uri.clone(), open_source.to_owned()).await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, uri);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "clean open buffer should suppress stale disk package source diagnostics: {diagnostics:#?}",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_do_not_publish_sibling_source_errors_for_current_document() {
    let temp = TempDir::new("ql-lsp-diagnostics-sibling-source-error");
    let current_source_path = temp.write(
        "workspace/app/src/main.ql",
        r#"
package demo.app

pub fn main() -> Int {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/src/broken.ql",
        r#"
package demo.app

pub fn broken( {
    return 1
}
"#,
    );
    temp.write(
        "workspace/app/qlang.toml",
        r#"
[package]
name = "app"
"#,
    );

    let uri = Url::from_file_path(&current_source_path).expect("source path should convert to URI");
    let source = std::fs::read_to_string(&current_source_path).expect("source should read");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service(&mut service).await;

    did_open_via_request(&mut service, uri.clone(), source).await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, uri);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "sibling source diagnostics should not be published for the current document: {diagnostics:#?}",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_accept_current_real_stdlib_workspace() {
    let temp = TempDir::new("ql-lsp-diagnostics-real-stdlib-workspace");
    let app_source = r#"
package demo.app

use std.option.Option as Option
use std.option.is_some as option_is_some
use std.result.ok_or as ok_or
use std.array.reverse as reverse
use std.core.clamp as clamp
use std.test.assert_eq as assert_eq

pub fn main() -> Int {
    let option_value: Option[Int] = Option.Some(42)
    let result_value = ok_or(option_value, 5)
    let values: [Int; 3] = reverse([1, 2, 3])
    return assert_eq(clamp(42, 0, 100), 42)
}
"#;
    let workspace = write_real_stdlib_workspace(&temp, app_source);
    let workspace_root_uri = Url::from_file_path(temp.path().join("workspace"))
        .expect("workspace root should convert to URI");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service_with_workspace_roots(&mut service, vec![workspace_root_uri]).await;

    did_open_via_request(
        &mut service,
        workspace.app_uri.clone(),
        app_source.to_owned(),
    )
    .await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, workspace.app_uri);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "current real stdlib API should not publish diagnostics: {diagnostics:#?}",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_accept_current_real_stdlib_package_sources() {
    let temp = TempDir::new("ql-lsp-diagnostics-real-stdlib-package-source");
    let app_source = r#"
package demo.app

use std.option.Option as Option
use std.result.ok_or as ok_or

pub fn main() -> Int {
    let maybe: Option[Int] = Option.None
    let value: Result[Int, Int] = ok_or(maybe, 0)
    return 0
}
"#;
    let workspace = write_real_stdlib_workspace(&temp, app_source);
    let result_source_path = real_stdlib_source_path(&workspace.stdlib_root, "result");
    let result_source = std::fs::read_to_string(&result_source_path)
        .expect("temp std.result source should exist")
        .replace("\r\n", "\n");
    let result_uri = Url::from_file_path(&result_source_path)
        .expect("temp std.result source path should convert to URI");
    let workspace_root_uri = Url::from_file_path(temp.path().join("workspace"))
        .expect("workspace root should convert to URI");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service_with_workspace_roots(&mut service, vec![workspace_root_uri]).await;

    did_open_via_request(&mut service, result_uri.clone(), result_source).await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, result_uri);
    assert!(
        diagnostics.diagnostics.is_empty(),
        "current real stdlib package source should publish no diagnostics: {diagnostics:#?}",
    );
}

#[tokio::test(flavor = "current_thread")]
async fn diagnostics_notifications_prefer_open_buffer_in_real_stdlib_workspace() {
    let temp = TempDir::new("ql-lsp-diagnostics-real-stdlib-open-buffer");
    let disk_app_source = r#"
package demo.app

use std.option.Option as Option
use std.option.is_some as option_is_some

pub fn main() -> Int {
    let option_value: Option[Int] = Option.Some(42)
    return 1
}
"#;
    let open_app_source = r#"
package demo.app

use std.option.Option as Option
use std.option.is_some as option_is_some

pub fn main( {
    let option_value: Option[Int] = Option.Some(42)
    return 1
}
"#;
    let workspace = write_real_stdlib_workspace(&temp, disk_app_source);
    let workspace_root_uri = Url::from_file_path(temp.path().join("workspace"))
        .expect("workspace root should convert to URI");
    let (mut service, mut socket) = LspService::new(Backend::new);
    initialize_service_with_workspace_roots(&mut service, vec![workspace_root_uri]).await;

    did_open_via_request(
        &mut service,
        workspace.app_uri.clone(),
        open_app_source.to_owned(),
    )
    .await;
    let diagnostics = next_publish_diagnostics(&mut socket);
    assert_eq!(diagnostics.uri, workspace.app_uri);
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("expected parameter name")),
        "real stdlib diagnostics should use the open buffer, not the valid disk source: {diagnostics:#?}",
    );
    assert!(
        diagnostics
            .diagnostics
            .iter()
            .all(|diagnostic| { !diagnostic.message.contains("missing interface artifact") }),
        "real stdlib dependencies should remain resolved while reporting open-buffer diagnostics",
    );
}
