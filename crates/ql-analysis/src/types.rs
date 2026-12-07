//! Shared data types for package analysis, dependency targets and broken-source scanning.

use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;

use ql_borrowck::BorrowckResult;
use ql_diagnostics::Diagnostic;
use ql_mir::MirModule;
use ql_project::BuildTargetKind;
use ql_project::InterfaceArtifact;
use ql_project::ProjectError;
use ql_project::ProjectManifest;
use ql_resolve::ResolutionMap;
use ql_span::Span;
use ql_typeck::TypeckResult;

use crate::binding::dependency_struct_binding_for_definition_target;
use crate::query::{QueryIndex, SymbolKind};
use crate::runtime::RuntimeRequirement;
/// Parsed-and-lowered semantic analysis snapshot shared by CLI and future LSP work.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub(crate) ast: ql_ast::Module,
    pub(crate) hir: ql_hir::Module,
    pub(crate) mir: MirModule,
    pub(crate) resolution: ResolutionMap,
    pub(crate) typeck: TypeckResult,
    pub(crate) borrowck: BorrowckResult,
    pub(crate) index: QueryIndex,
    pub(crate) runtime_requirements: Vec<RuntimeRequirement>,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

#[derive(Clone, Debug)]
pub struct PackageModuleAnalysis {
    pub(crate) path: PathBuf,
    pub(crate) analysis: Analysis,
}

#[derive(Clone, Debug)]
pub struct DependencyInterface {
    pub(crate) manifest: ProjectManifest,
    pub(crate) interface_path: PathBuf,
    pub(crate) artifact: InterfaceArtifact,
    pub(crate) symbols: Vec<DependencySymbol>,
}

#[derive(Clone, Debug)]
pub struct PackageAnalysis {
    pub(crate) manifest: ProjectManifest,
    pub(crate) modules: Vec<PackageModuleAnalysis>,
    pub(crate) dependencies: Vec<DependencyInterface>,
    pub(crate) import_diagnostics: Vec<PackageModuleDiagnostics>,
}

/// The diagnostics a module's `use` declarations earned, with the source they
/// were produced from.
///
/// They are not an analysis failure: an editor completes the import the cursor
/// sits in, so a `use` naming nothing yet is a normal intermediate state of a
/// module that still has to analyze, and the LSP needs the analysis to build
/// completions from. Commands that report (`ql check`, `ql build`, `ql test`)
/// print them and fail.
#[derive(Clone, Debug)]
pub struct PackageModuleDiagnostics {
    pub(crate) path: PathBuf,
    pub(crate) source: String,
    pub(crate) diagnostics: Vec<Diagnostic>,
    /// 该单元对应的包构建目标种类（lib/bin/source）；导入诊断等非目标单元为 `None`。
    pub(crate) target_kind: Option<BuildTargetKind>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencySymbol {
    pub package_name: String,
    pub source_path: String,
    pub kind: SymbolKind,
    pub name: String,
    pub detail: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImplementationTarget {
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyImplementationTarget {
    pub manifest_path: PathBuf,
    pub source_path: String,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyHoverInfo {
    pub span: Span,
    pub package_name: String,
    pub source_path: String,
    pub kind: SymbolKind,
    pub name: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyDefinitionTarget {
    pub package_name: String,
    pub manifest_path: PathBuf,
    pub source_path: String,
    pub kind: SymbolKind,
    pub name: String,
    pub path: PathBuf,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyResolvedTarget {
    pub import_span: Span,
    pub package_name: String,
    pub manifest_path: PathBuf,
    pub source_path: String,
    pub kind: SymbolKind,
    pub name: String,
    pub detail: String,
    pub path: PathBuf,
    pub definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyImportSemanticTarget {
    pub span: Span,
    pub package_name: String,
    pub kind: SymbolKind,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyEnumCompletionTarget {
    pub package_name: String,
    pub manifest_path: PathBuf,
    pub source_path: String,
    pub enum_name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyStructCompletionTarget {
    pub package_name: String,
    pub manifest_path: PathBuf,
    pub source_path: String,
    pub struct_name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DependencyStructFieldCompletionTarget {
    pub target: DependencyStructCompletionTarget,
    pub excluded_field_names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyImportOccurrence {
    pub(crate) local_name: String,
    pub(crate) span: Span,
    pub(crate) is_definition: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceDependencyImportOccurrence {
    pub(crate) local_name: String,
    pub(crate) span: Span,
    pub(crate) is_definition: bool,
    pub(crate) target: DependencyResolvedTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceParameterCandidate {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) type_root: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceLocalCandidate {
    pub(crate) name: String,
    pub(crate) span: Span,
    pub(crate) rhs_value: Option<BrokenSourceValueCandidate>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceValueCandidate {
    pub(crate) root_name: String,
    pub(crate) root_span: Span,
    pub(crate) root_called: bool,
    pub(crate) root_question_unwrap: bool,
    pub(crate) root_indexed_iterable: bool,
    pub(crate) segments: Vec<BrokenSourceValueSegment>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceValueSegment {
    pub(crate) name: String,
    pub(crate) kind: BrokenSourceValueSegmentKind,
    pub(crate) question_unwrap: bool,
    pub(crate) indexed_iterable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BrokenSourceValueSegmentKind {
    Field,
    Method,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BrokenSourceDependencyMemberSite {
    pub(crate) receiver_candidate: BrokenSourceValueCandidate,
    pub(crate) member_span: Span,
    pub(crate) member_name: String,
    pub(crate) member_kind: BrokenSourceValueSegmentKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyValueOccurrence {
    pub(crate) kind: SymbolKind,
    pub(crate) local_name: String,
    pub(crate) reference_span: Span,
    pub(crate) definition_span: Span,
    pub(crate) definition_rename: DependencyValueDefinitionRename,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) path: PathBuf,
    pub(crate) is_definition: bool,
}

#[derive(Debug)]
pub enum PackageAnalysisError {
    Project(ProjectError),
    Read {
        path: PathBuf,
        error: std::io::Error,
    },
    SourceDiagnostics {
        path: PathBuf,
        source: String,
        diagnostics: Vec<Diagnostic>,
    },
    /// 一个包内多个 target 同时失败时的聚合结果。
    ///
    /// 单一失败仍然返回 [`PackageAnalysisError::SourceDiagnostics`]，因此既有
    /// 打印与测试契约不变；只有至少两个单元失败时才用本变体。
    MultiSourceDiagnostics {
        units: Vec<PackageModuleDiagnostics>,
    },
    InterfaceNotFound {
        package_name: String,
        path: PathBuf,
    },
    InterfaceParse {
        path: PathBuf,
        message: String,
    },
}

impl PackageModuleAnalysis {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn analysis(&self) -> &Analysis {
        &self.analysis
    }
}

impl PackageModuleDiagnostics {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn target_kind(&self) -> Option<BuildTargetKind> {
        self.target_kind
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyVariantTarget {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) enum_name: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructFieldOccurrence {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug)]
pub(crate) struct DependencyValueBinding {
    pub(crate) kind: SymbolKind,
    pub(crate) local_name: String,
    pub(crate) definition_span: Span,
    pub(crate) definition_rename: DependencyValueDefinitionRename,
    pub(crate) dependency: DependencyStructBinding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DependencyValueDefinitionRename {
    Direct,
    StructShorthandField { field_name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyMethodOccurrence {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructFieldCompletionSite {
    pub(crate) root_name: String,
    pub(crate) excluded_field_names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructFieldTarget {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyMethodTarget {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyValueTarget {
    pub(crate) reference_span: Span,
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructBinding {
    pub(crate) package_name: String,
    pub(crate) manifest_path: PathBuf,
    pub(crate) source_path: String,
    pub(crate) struct_name: String,
    pub(crate) detail: String,
    pub(crate) path: PathBuf,
    pub(crate) definition_span: Span,
    pub(crate) fields: HashMap<String, DependencyStructResolvedField>,
    pub(crate) methods: HashMap<String, DependencyStructResolvedMethod>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructResolvedField {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) ty: String,
    pub(crate) definition_span: Span,
    pub(crate) type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) question_type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) iterable_element_type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) question_iterable_element_type_definition: Option<DependencyDefinitionTarget>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DependencyStructResolvedMethod {
    pub(crate) name: String,
    pub(crate) source_path: String,
    pub(crate) detail: String,
    pub(crate) return_type: Option<String>,
    pub(crate) definition_span: Span,
    pub(crate) return_type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) question_return_type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) iterable_element_type_definition: Option<DependencyDefinitionTarget>,
    pub(crate) question_iterable_element_type_definition: Option<DependencyDefinitionTarget>,
}

pub(crate) type DependencyIterableScopes = Vec<HashMap<String, Option<DependencyStructBinding>>>;

pub(crate) fn dependency_value_target_for_occurrence(
    package: &PackageAnalysis,
    occurrence: &DependencyValueOccurrence,
) -> Option<DependencyValueTarget> {
    let binding = dependency_struct_binding_for_definition_target(
        package,
        &DependencyDefinitionTarget {
            package_name: occurrence.package_name.clone(),
            manifest_path: occurrence.manifest_path.clone(),
            source_path: occurrence.source_path.clone(),
            kind: SymbolKind::Struct,
            name: occurrence.struct_name.clone(),
            path: occurrence.path.clone(),
            span: occurrence.definition_span,
        },
    )?;
    Some(DependencyValueTarget {
        reference_span: occurrence.reference_span,
        package_name: occurrence.package_name.clone(),
        manifest_path: occurrence.manifest_path.clone(),
        source_path: occurrence.source_path.clone(),
        struct_name: occurrence.struct_name.clone(),
        detail: binding.detail,
        path: occurrence.path.clone(),
        definition_span: binding.definition_span,
    })
}

pub(crate) fn dependency_struct_bindings_match(
    left: &DependencyStructBinding,
    right: &DependencyStructBinding,
) -> bool {
    left.package_name == right.package_name
        && left.source_path == right.source_path
        && left.struct_name == right.struct_name
        && left.path == right.path
}
