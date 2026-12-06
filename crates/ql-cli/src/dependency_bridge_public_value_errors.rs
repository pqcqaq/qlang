use std::path::Path;

use crate::build_plan::{PrepareProjectTargetBuildError, PrepareProjectTargetBuildFailureKind};
use crate::dependency_bridge_names::DependencyExternOwner;
use crate::dependency_bridge_reporting::{
    report_direct_dependency_local_conflict, report_direct_dependency_symbol_conflict,
    report_direct_dependency_unsupported_bridge_symbol,
};

pub(crate) enum DependencyPublicValueBridgeError {
    DependencyConflict {
        symbol: String,
        owner: DependencyExternOwner,
    },
    LocalConflict {
        symbol: String,
    },
    /// The ordered bridge symbol had no matching public global candidate, or a
    /// symbol the bridge already ordered was no longer bridgeable. Both are
    /// internal invariant breaches; they are surfaced as errors instead of
    /// panicking so a future bridge rewrite cannot abort the CLI.
    UnsupportedSymbol {
        symbol: String,
    },
}

pub(crate) fn report_direct_dependency_value_bridge_error(
    command_label: &str,
    dependency_package: &str,
    error: DependencyPublicValueBridgeError,
) {
    match error {
        DependencyPublicValueBridgeError::DependencyConflict { symbol, owner } => {
            report_direct_dependency_symbol_conflict(
                command_label,
                "public value",
                &symbol,
                &owner.package_name,
                dependency_package,
                "keep direct dependency public value names unique until package-qualified dependency value lowering lands",
            );
        }
        DependencyPublicValueBridgeError::UnsupportedSymbol { symbol } => {
            report_direct_dependency_unsupported_bridge_symbol(
                command_label,
                "public value",
                &symbol,
                dependency_package,
                "direct dependency public value bridge",
            );
        }
        DependencyPublicValueBridgeError::LocalConflict { symbol } => {
            report_direct_dependency_local_conflict(
                command_label,
                "public value",
                &symbol,
                dependency_package,
                "rename the local top-level item or avoid importing a direct dependency public value with the same original symbol name",
            );
        }
    }
}

pub(crate) fn dependency_value_bridge_target_prep_error(
    error: DependencyPublicValueBridgeError,
    dependency_package: &str,
    dependency_manifest_path: &Path,
) -> PrepareProjectTargetBuildError {
    let failure_kind = match error {
        DependencyPublicValueBridgeError::DependencyConflict { symbol, owner } => {
            PrepareProjectTargetBuildFailureKind::DependencyValueConflict {
                symbol,
                first_package: owner.package_name,
                first_manifest_path: owner.manifest_path,
                conflicting_package: dependency_package.to_owned(),
                conflicting_manifest_path: dependency_manifest_path.to_path_buf(),
            }
        }
        DependencyPublicValueBridgeError::UnsupportedSymbol { symbol } => {
            PrepareProjectTargetBuildFailureKind::DependencyValueUnsupportedSymbol {
                symbol,
                dependency_package: dependency_package.to_owned(),
                dependency_manifest_path: dependency_manifest_path.to_path_buf(),
            }
        }
        DependencyPublicValueBridgeError::LocalConflict { symbol } => {
            PrepareProjectTargetBuildFailureKind::DependencyValueLocalConflict {
                symbol,
                dependency_package: dependency_package.to_owned(),
                dependency_manifest_path: dependency_manifest_path.to_path_buf(),
            }
        }
    };
    PrepareProjectTargetBuildError {
        failure_kind: Box::new(failure_kind),
    }
}

#[cfg(test)]
#[path = "dependency_bridge_public_value_errors_tests.rs"]
mod tests;
