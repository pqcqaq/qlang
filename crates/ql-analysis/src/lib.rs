//! The semantic analysis layer shared by the CLI and the language server.
//!
//! [`analyze_source`] returns an [`Analysis`] snapshot; every editor-facing query
//! (definition, references, hover, completion, rename, semantic tokens) is a method on it,
//! so the CLI and the LSP cannot disagree about a program.

mod analysis_queries;
mod binding;
mod binding_value;
mod broken_source;
mod completion_resolution;
mod completion_sites;
mod dependency_imports;
mod dependency_interface;
mod dependency_methods;
mod dependency_semantic;
mod frontend_provider;
mod implementation;
mod member_completion;
mod occurrences;
mod package;
mod package_analysis;
mod package_analysis_queries;
mod qlf_process;
mod query;
mod rename;
mod root_binding;
mod runtime;
mod struct_field_occurrences;
mod symbol_index;
mod types;
mod unknown_member_hints;
mod value_occurrences;

pub use frontend_provider::{
    FrontendKind, FrontendOptions, analyze_source_with_frontend,
};
pub use qlf_process::{DEFAULT_FRONTEND_TIMEOUT, QLF_CONTRACT_VERSION, QLF_ENV_VAR, QLF_TIMEOUT_ENV_VAR};
pub use package::{
    OverloadSelection, analyze_available_package_dependencies, analyze_package,
    analyze_package_dependencies, analyze_package_with_available_dependencies,
    analyze_package_with_source_overrides, analyze_source, collect_overload_selections,
};
pub use query::{
    AsyncContextInfo, AsyncOperatorKind, CallHierarchyItem, CompletionItem, DefinitionTarget,
    DocumentSymbolTarget, HoverInfo, IncomingCall, LoopControlContextInfo, LoopControlKind,
    OutgoingCall, ReferenceTarget, RenameEdit, RenameError, RenameResult, RenameTarget,
    SemanticTokenOccurrence, SymbolKind, TypeHierarchyItem,
};
pub use root_binding::parse_errors_to_diagnostics;
pub use runtime::RuntimeRequirement;
pub use types::{
    Analysis, DependencyDefinitionTarget, DependencyEnumCompletionTarget, DependencyHoverInfo,
    DependencyImplementationTarget, DependencyImportSemanticTarget, DependencyInterface,
    DependencyResolvedTarget, DependencyStructCompletionTarget,
    DependencyStructFieldCompletionTarget, DependencySymbol, ImplementationTarget, PackageAnalysis,
    PackageAnalysisError, PackageModuleAnalysis, PackageModuleDiagnostics,
};

#[cfg(test)]
mod tests;
