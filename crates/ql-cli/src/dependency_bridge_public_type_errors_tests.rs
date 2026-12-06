use std::path::{Path, PathBuf};

use super::*;

#[test]
fn type_bridge_target_prep_error_preserves_local_conflict_context() {
    let error = dependency_type_bridge_target_prep_error(
        DependencyPublicTypeBridgeError::LocalConflict {
            symbol: "Box".to_owned(),
        },
        "dep",
        Path::new("workspace/dep/qlang.toml"),
    );

    match *error.failure_kind {
        PrepareProjectTargetBuildFailureKind::DependencyTypeLocalConflict {
            symbol,
            dependency_package,
            dependency_manifest_path,
        } => {
            assert_eq!(symbol, "Box");
            assert_eq!(dependency_package, "dep");
            assert_eq!(
                dependency_manifest_path,
                PathBuf::from("workspace/dep/qlang.toml")
            );
        }
        _ => panic!("expected dependency type local conflict"),
    }
}

#[test]
fn type_bridge_target_prep_error_preserves_dependency_conflict_context() {
    let error = dependency_type_bridge_target_prep_error(
        DependencyPublicTypeBridgeError::DependencyConflict {
            symbol: "Box".to_owned(),
            owner: DependencyExternOwner {
                package_name: "first".to_owned(),
                manifest_path: PathBuf::from("workspace/first/qlang.toml"),
            },
        },
        "second",
        Path::new("workspace/second/qlang.toml"),
    );

    match *error.failure_kind {
        PrepareProjectTargetBuildFailureKind::DependencyTypeConflict {
            symbol,
            first_package,
            first_manifest_path,
            conflicting_package,
            conflicting_manifest_path,
        } => {
            assert_eq!(symbol, "Box");
            assert_eq!(first_package, "first");
            assert_eq!(
                first_manifest_path,
                PathBuf::from("workspace/first/qlang.toml")
            );
            assert_eq!(conflicting_package, "second");
            assert_eq!(
                conflicting_manifest_path,
                PathBuf::from("workspace/second/qlang.toml")
            );
        }
        _ => panic!("expected dependency type conflict"),
    }
}

#[test]
fn type_bridge_target_prep_error_reports_unsupported_symbol_instead_of_panicking() {
    let error = dependency_type_bridge_target_prep_error(
        DependencyPublicTypeBridgeError::UnsupportedSymbol {
            symbol: "Missing".to_owned(),
        },
        "dep",
        Path::new("workspace/dep/qlang.toml"),
    );

    match *error.failure_kind {
        PrepareProjectTargetBuildFailureKind::DependencyTypeUnsupportedSymbol {
            symbol,
            dependency_package,
            dependency_manifest_path,
        } => {
            assert_eq!(symbol, "Missing");
            assert_eq!(dependency_package, "dep");
            assert_eq!(
                dependency_manifest_path,
                PathBuf::from("workspace/dep/qlang.toml")
            );
        }
        _ => panic!("expected dependency type unsupported symbol"),
    }
}
