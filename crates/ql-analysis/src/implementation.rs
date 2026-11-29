//! Resolving implementation targets for dependency types and traits.

use ql_ast::ItemKind as AstItemKind;

use crate::package::package_module_source_path;
use crate::types::{DependencyImplementationTarget, PackageAnalysis};
pub(crate) fn dependency_type_expr_targets_name(ty: &ql_ast::TypeExpr, name: &str) -> bool {
    let ql_ast::TypeExprKind::Named { path, .. } = &ty.kind else {
        return false;
    };
    path.segments.last().is_some_and(|segment| segment == name)
}

pub(crate) fn package_implementation_targets_for_type(
    package: &PackageAnalysis,
    type_name: &str,
) -> Vec<DependencyImplementationTarget> {
    let mut targets = Vec::new();

    for module in &package.modules {
        let Some(module_source_path) = package_module_source_path(package, module.path()) else {
            continue;
        };
        for item in &module.analysis().ast().items {
            match &item.kind {
                AstItemKind::Impl(impl_block)
                    if dependency_type_expr_targets_name(&impl_block.target, type_name) =>
                {
                    targets.push(DependencyImplementationTarget {
                        manifest_path: package.manifest.manifest_path.clone(),
                        source_path: module_source_path.clone(),
                        span: item.span,
                    });
                }
                AstItemKind::Extend(extend_block)
                    if dependency_type_expr_targets_name(&extend_block.target, type_name) =>
                {
                    targets.push(DependencyImplementationTarget {
                        manifest_path: package.manifest.manifest_path.clone(),
                        source_path: module_source_path.clone(),
                        span: item.span,
                    });
                }
                _ => {}
            }
        }
    }

    targets
}

pub(crate) fn package_implementation_targets_for_trait(
    package: &PackageAnalysis,
    trait_name: &str,
) -> Vec<DependencyImplementationTarget> {
    let mut targets = Vec::new();

    for module in &package.modules {
        let Some(module_source_path) = package_module_source_path(package, module.path()) else {
            continue;
        };
        for item in &module.analysis().ast().items {
            let AstItemKind::Impl(impl_block) = &item.kind else {
                continue;
            };
            if impl_block
                .trait_ty
                .as_ref()
                .is_some_and(|trait_ty| dependency_type_expr_targets_name(trait_ty, trait_name))
            {
                targets.push(DependencyImplementationTarget {
                    manifest_path: package.manifest.manifest_path.clone(),
                    source_path: module_source_path.clone(),
                    span: item.span,
                });
            }
        }
    }

    targets
}
