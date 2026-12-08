//! Package and dependency loading entry points.

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use ql_borrowck::analyze_module as analyze_borrowck;
use ql_diagnostics::Diagnostic;
use ql_hir::lower_module;
use ql_mir::lower_module_with_typeck as lower_mir_with_typeck;
use ql_parser::parse_source;
use ql_project::BuildTargetKind;
use ql_project::InterfaceError;
use ql_project::ProjectManifest;
use ql_project::collect_package_sources;
use ql_project::default_interface_path;
use ql_project::discover_package_build_targets;
use ql_project::load_interface_artifact;
use ql_project::load_project_manifest;
use ql_project::load_reference_manifests;
use ql_resolve::resolve_module;
use ql_typeck::analyze_module as analyze_types;

use crate::dependency_imports::dependency_import_diagnostics;
use crate::dependency_methods::imported_method_table;
use crate::query::QueryIndex;
use crate::root_binding::parse_errors_to_diagnostics;
use crate::runtime;
use crate::symbol_index::index_dependency_symbols;
use crate::types::{
    Analysis, DependencyInterface, PackageAnalysis, PackageAnalysisError, PackageModuleAnalysis,
    PackageModuleDiagnostics,
};
use crate::unknown_member_hints::enrich_unknown_member_diagnostics;
/// Analyze one source string. Parse failures are returned as diagnostics directly.
/// Resolution and type diagnostics are stored on the returned [`Analysis`] even when errors exist.
pub fn analyze_source(source: &str) -> Result<Analysis, Vec<Diagnostic>> {
    let ast = parse_source(source).map_err(parse_errors_to_diagnostics)?;
    let hir = lower_module(&ast);
    Ok(analyze_ast_and_hir(source, ast, hir))
}

/// Analyze an already parsed and lowered module.
///
/// The frontend provider supplies `ast` and `hir` from another frontend (the
/// self-hosted one); every pass after lowering is shared so both frontends keep
/// the same [`Analysis`] shape.
pub(crate) fn analyze_ast_and_hir(
    source: &str,
    ast: ql_ast::Module,
    hir: ql_hir::Module,
) -> Analysis {
    let resolution = resolve_module(&hir);
    let typeck = analyze_types(&hir, &resolution);
    let mir = lower_mir_with_typeck(&hir, &resolution, &typeck);
    let borrowck = analyze_borrowck(&hir, &resolution, &typeck, &mir);
    let index = QueryIndex::build(source, &hir, &resolution, &typeck);
    let runtime_requirements = runtime::collect_runtime_requirements(source, &hir);
    let mut diagnostics = resolution.diagnostics.clone();
    diagnostics.extend(typeck.diagnostics().iter().cloned());
    diagnostics.extend(borrowck.diagnostics().iter().cloned());

    Analysis {
        ast,
        hir,
        mir,
        resolution,
        typeck,
        borrowck,
        index,
        runtime_requirements,
        diagnostics,
    }
}

/// One call whose callee names an overloaded function, together with the
/// declaration the type checker selected for it.
///
/// [`span`](Self::span) is the span of the callee expression (the name), not of
/// the whole call, so a caller can compare it against a rewritten callee.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverloadSelection {
    span: ql_span::Span,
    name: String,
    is_generic: bool,
}

impl OverloadSelection {
    /// Span of the callee expression.
    pub fn span(&self) -> ql_span::Span {
        self.span
    }

    /// Name of the selected declaration.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the selected declaration has its own generic parameters.
    pub fn is_generic(&self) -> bool {
        self.is_generic
    }
}

/// Report every overloaded call in `source` together with the declaration the type
/// checker selected for it.
///
/// A caller that rewrites calls by name can use this to leave calls that the type
/// checker resolved to a non-generic declaration alone. Sources that fail to parse
/// report no selections.
pub fn collect_overload_selections(source: &str) -> Vec<OverloadSelection> {
    let Ok(analysis) = analyze_source(source) else {
        return Vec::new();
    };
    let mut selections = analysis
        .typeck
        .call_targets()
        .map(|(callee, function)| OverloadSelection {
            span: analysis.hir.expr(callee).span,
            name: analysis.hir.function(function).name.clone(),
            is_generic: !analysis.hir.function(function).generics.is_empty(),
        })
        .collect::<Vec<_>>();
    selections.sort_by_key(|selection| (selection.span.start, selection.span.end));
    selections
}

pub fn analyze_package(path: &Path) -> Result<PackageAnalysis, PackageAnalysisError> {
    analyze_package_with_source_overrides(path, |_, _, _| None)
}

/// Analyze one package, letting `override_source` supply an alternative copy of a
/// module's source when the plain analysis reports errors.
///
/// A module's plain analysis resolves no dependency declaration at all: a
/// dependency's public types stay opaque there, so checks that need their shape
/// (a `?` operand, an enum's variant list) can only work on a copy of the
/// source that carries the dependency declarations. `override_source` returns
/// such a copy for the modules that need it, and the module is accepted when
/// that copy analyzes cleanly; the analysis stored on the result stays the
/// plain one, because the override's extra declarations are an implementation
/// detail of the checks, not part of the module.
pub fn analyze_package_with_source_overrides(
    path: &Path,
    override_source: impl Fn(&ProjectManifest, &Path, &str) -> Option<String>,
) -> Result<PackageAnalysis, PackageAnalysisError> {
    let manifest = load_project_manifest(path).map_err(PackageAnalysisError::Project)?;
    let files = collect_package_sources(&manifest).map_err(PackageAnalysisError::Project)?;

    let target_kinds = package_build_target_kinds(&manifest);
    let mut modules = Vec::with_capacity(files.len());
    let mut sources = Vec::with_capacity(files.len());
    // 聚合顺序固定为 `collect_package_sources` 排序后的文件顺序，失败单元按此
    // 顺序压栈；上报时的诊断与汇总行因此可复现。
    let mut failing_sources: Vec<PackageModuleDiagnostics> = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).map_err(|error| PackageAnalysisError::Read {
            path: file.clone(),
            error,
        })?;
        let analysis = match analyze_source(&source) {
            Ok(analysis) => analysis,
            Err(diagnostics) => {
                failing_sources.push(package_module_diagnostics(
                    &target_kinds,
                    file,
                    source,
                    diagnostics,
                ));
                continue;
            }
        };
        if analysis.has_errors()
            && override_source_clears_errors(&override_source, &manifest, &file, &source)
        {
            sources.push(source);
            modules.push(PackageModuleAnalysis {
                path: file,
                analysis,
            });
            continue;
        }
        if analysis.has_errors() {
            // 为什么在这里再加载一次依赖：单模块分析不解析依赖，所以“依赖包给
            // 内建类型挂了方法、消费者漏导入”在这里只表现为 unknown member；而
            // 依赖接口本来要等到下面导入检查才加载。把提示补早一点，用户拿到的
            // 仍是同一条早期错误，只是多了“哪个包定义、导入怎么写”。加载失败
            // 不归这条错误路径管（导入检查会报），此时干脆不给提示。
            failing_sources.push(package_module_diagnostics(
                &target_kinds,
                file,
                source,
                analysis.diagnostics().to_vec(),
            ));
            continue;
        }
        sources.push(source);
        modules.push(PackageModuleAnalysis {
            path: file,
            analysis,
        });
    }

    if !failing_sources.is_empty() {
        let dependencies = load_package_dependencies(&manifest).unwrap_or_default();
        for unit in &mut failing_sources {
            enrich_unknown_member_diagnostics(&mut unit.diagnostics, &dependencies);
        }
        return Err(source_diagnostics_error(failing_sources));
    }

    let dependencies = load_package_dependencies(&manifest)?;

    // A clean module resolves no dependency declaration at all, so a call into
    // an imported type would stay unchecked. The imported type's public methods
    // come from the dependency interfaces, and the checker reports what the
    // plain pass cannot see: a missing, private, or ambiguous method.
    let mut imported_method_failures = Vec::new();
    for (module, source) in modules.iter().zip(sources.iter()) {
        if module.analysis.has_errors() {
            continue;
        }
        let imported_methods = imported_method_table(module.analysis.resolution(), &dependencies);
        if imported_methods.is_empty() {
            continue;
        }
        let typeck = ql_typeck::analyze_module_with_imported_methods(
            module.analysis.hir(),
            module.analysis.resolution(),
            &imported_methods,
        );
        if !typeck.diagnostics().is_empty() {
            imported_method_failures.push(package_module_diagnostics(
                &target_kinds,
                module.path.clone(),
                source.clone(),
                typeck.diagnostics().to_vec(),
            ));
        }
    }
    if !imported_method_failures.is_empty() {
        return Err(source_diagnostics_error(imported_method_failures));
    }

    let mut import_diagnostics = Vec::new();
    for (module, source) in modules.iter().zip(sources.iter()) {
        let diagnostics = dependency_import_diagnostics(&module.analysis.ast, &dependencies);
        if diagnostics.is_empty() {
            continue;
        }
        import_diagnostics.push(PackageModuleDiagnostics {
            path: module.path.clone(),
            source: source.clone(),
            diagnostics,
            target_kind: None,
        });
    }

    Ok(PackageAnalysis {
        manifest,
        modules,
        dependencies,
        import_diagnostics,
    })
}

/// Whether the override copy of `source` analyzes cleanly, so the reported
/// errors are only the ones the missing dependency declarations cause.
fn override_source_clears_errors(
    override_source: &impl Fn(&ProjectManifest, &Path, &str) -> Option<String>,
    manifest: &ProjectManifest,
    module_path: &Path,
    source: &str,
) -> bool {
    let Some(overridden) = override_source(manifest, module_path, source) else {
        return false;
    };
    if overridden == source {
        return false;
    }
    match analyze_source(&overridden) {
        Ok(analysis) => !analysis.has_errors(),
        Err(_) => false,
    }
}

fn package_module_diagnostics(
    target_kinds: &HashMap<PathBuf, BuildTargetKind>,
    path: PathBuf,
    source: String,
    diagnostics: Vec<Diagnostic>,
) -> PackageModuleDiagnostics {
    let target_kind = target_kinds.get(&target_path_key(&path)).copied();
    PackageModuleDiagnostics {
        path,
        source,
        diagnostics,
        target_kind,
    }
}

/// 目标种类只用于稳定标注（lib/bin/source）。构建目标发现失败时退化为不带
/// 种类，不影响诊断本身——这里绝不能因为标注信息而让分析失败。
fn package_build_target_kinds(manifest: &ProjectManifest) -> HashMap<PathBuf, BuildTargetKind> {
    let Ok(targets) = discover_package_build_targets(manifest) else {
        return HashMap::new();
    };
    targets
        .into_iter()
        .map(|target| (target_path_key(&target.path), target.kind))
        .collect()
}

fn target_path_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn source_diagnostics_error(mut units: Vec<PackageModuleDiagnostics>) -> PackageAnalysisError {
    debug_assert!(!units.is_empty(), "a failing package needs a unit");
    if units.len() == 1 {
        let unit = units.pop().expect("checked above");
        // 单一失败保持旧变体与旧输出，多失败才聚合。
        PackageAnalysisError::SourceDiagnostics {
            path: unit.path,
            source: unit.source,
            diagnostics: unit.diagnostics,
        }
    } else {
        PackageAnalysisError::MultiSourceDiagnostics { units }
    }
}

pub fn analyze_package_dependencies(path: &Path) -> Result<PackageAnalysis, PackageAnalysisError> {
    let manifest = load_project_manifest(path).map_err(PackageAnalysisError::Project)?;
    let dependencies = load_package_dependencies(&manifest)?;
    Ok(PackageAnalysis {
        manifest,
        modules: Vec::new(),
        dependencies,
        import_diagnostics: Vec::new(),
    })
}

pub fn analyze_available_package_dependencies(
    path: &Path,
) -> Result<Vec<DependencyInterface>, PackageAnalysisError> {
    let manifest = load_project_manifest(path).map_err(PackageAnalysisError::Project)?;
    Ok(load_available_package_dependencies(&manifest))
}

pub fn analyze_package_with_available_dependencies(
    path: &Path,
) -> Result<PackageAnalysis, PackageAnalysisError> {
    let manifest = load_project_manifest(path).map_err(PackageAnalysisError::Project)?;
    let dependencies = load_available_package_dependencies(&manifest);
    Ok(PackageAnalysis {
        manifest,
        modules: Vec::new(),
        dependencies,
        import_diagnostics: Vec::new(),
    })
}

fn load_package_dependencies(
    manifest: &ProjectManifest,
) -> Result<Vec<DependencyInterface>, PackageAnalysisError> {
    let dependency_manifests =
        load_reference_manifests(manifest).map_err(PackageAnalysisError::Project)?;
    let mut dependencies = Vec::with_capacity(dependency_manifests.len());
    for dependency_manifest in dependency_manifests {
        let interface_path =
            default_interface_path(&dependency_manifest).map_err(PackageAnalysisError::Project)?;
        if !interface_path.is_file() {
            let package_name = dependency_manifest
                .package
                .as_ref()
                .map(|package| package.name.clone())
                .unwrap_or_else(|| "<unknown>".to_owned());
            return Err(PackageAnalysisError::InterfaceNotFound {
                package_name,
                path: interface_path,
            });
        }
        let artifact = load_interface_artifact(&interface_path).map_err(|error| match error {
            InterfaceError::Read { path, error } => PackageAnalysisError::Read { path, error },
            InterfaceError::Parse { path, message } => {
                PackageAnalysisError::InterfaceParse { path, message }
            }
        })?;
        let symbols = index_dependency_symbols(&artifact);
        dependencies.push(DependencyInterface {
            manifest: dependency_manifest,
            interface_path,
            artifact,
            symbols,
        });
    }
    Ok(dependencies)
}

fn load_available_package_dependencies(manifest: &ProjectManifest) -> Vec<DependencyInterface> {
    let manifest_dir = manifest
        .manifest_path
        .parent()
        .unwrap_or_else(|| Path::new("."));
    let mut dependencies = Vec::with_capacity(manifest.references.packages.len());

    for package in &manifest.references.packages {
        let dependency_manifest = match load_project_manifest(&manifest_dir.join(package)) {
            Ok(manifest) => manifest,
            Err(_) => continue,
        };
        let interface_path = match default_interface_path(&dependency_manifest) {
            Ok(path) => path,
            Err(_) => continue,
        };
        if !interface_path.is_file() {
            continue;
        }
        let artifact = match load_interface_artifact(&interface_path) {
            Ok(artifact) => artifact,
            Err(_) => continue,
        };
        let symbols = index_dependency_symbols(&artifact);
        dependencies.push(DependencyInterface {
            manifest: dependency_manifest,
            interface_path,
            artifact,
            symbols,
        });
    }

    dependencies
}

fn normalized_relative_source_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub(crate) fn normalized_module_source_path(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_owned()
}

pub(crate) fn package_module_source_path(
    package: &PackageAnalysis,
    module_path: &Path,
) -> Option<String> {
    let package_root = package.manifest.manifest_path.parent()?;
    let relative_path = module_path.strip_prefix(package_root).ok()?;
    Some(normalized_relative_source_path(relative_path))
}

pub(crate) fn package_module_matches_source_path(
    package: &PackageAnalysis,
    module_path: &Path,
    source_path: &str,
) -> bool {
    package_module_source_path(package, module_path)
        .is_some_and(|relative_path| relative_path == normalized_module_source_path(source_path))
}
