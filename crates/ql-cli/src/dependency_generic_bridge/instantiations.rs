use std::collections::BTreeSet;

use super::enum_bindings::EnumTypeBindings;
#[cfg(test)]
use super::enum_bindings::collect_root_call_enum_type_bindings;
use super::function_bindings::{FunctionTypeBindings, dependency_imported_local_names};
use super::instantiation_block_scanner::collect_dependency_generic_function_instantiations_from_block;
use super::instantiation_scan_context::InstantiationScanContext;
pub(super) use super::instantiation_scan_context::PublicFunctionCallInstantiation;
use super::instantiation_scanner::collect_dependency_generic_function_instantiations_from_item;
use super::struct_bindings::StructTypeBindings;
#[cfg(test)]
use super::struct_bindings::collect_root_call_struct_type_bindings;
use super::substitutions::TypeSubstitutions;
use super::value_bindings::{
    ValueTypeBindings, collect_function_param_type_bindings_with_substitutions,
    collect_root_value_type_bindings,
};
use ql_ast::{FunctionDecl, Item, ItemKind, Module};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PublicFunctionCallInstantiations {
    pub(super) saw_call: bool,
    pub(super) instantiations: Vec<PublicFunctionCallInstantiation>,
}

impl PublicFunctionCallInstantiations {
    fn none() -> Self {
        Self {
            saw_call: false,
            instantiations: Vec::new(),
        }
    }

    fn from_context(context: InstantiationScanContext<'_>) -> Self {
        let (saw_call, instantiations) = context.finish();
        Self {
            saw_call,
            instantiations,
        }
    }
}

#[cfg(test)]
fn collect_public_function_instantiations(
    root_module: &Module,
    module_import_path: &[String],
    dependency_module: &Module,
    function: &FunctionDecl,
) -> BTreeSet<TypeSubstitutions> {
    let function_bindings = FunctionTypeBindings::new();
    let enum_bindings =
        collect_root_call_enum_type_bindings(root_module, module_import_path, dependency_module);
    let struct_bindings =
        collect_root_call_struct_type_bindings(root_module, module_import_path, dependency_module);
    collect_public_function_call_instantiations(
        root_module,
        module_import_path,
        function,
        &function_bindings,
        &enum_bindings,
        &struct_bindings,
    )
    .into_iter()
    .map(|instantiation| instantiation.substitutions)
    .collect()
}

#[cfg(test)]
pub(super) fn collect_public_function_call_instantiations(
    root_module: &Module,
    module_import_path: &[String],
    function: &FunctionDecl,
    function_bindings: &FunctionTypeBindings,
    enum_bindings: &EnumTypeBindings,
    struct_bindings: &StructTypeBindings,
) -> Vec<PublicFunctionCallInstantiation> {
    collect_public_function_call_instantiation_status(
        root_module,
        module_import_path,
        function,
        function_bindings,
        enum_bindings,
        struct_bindings,
    )
    .instantiations
}

pub(super) fn collect_public_function_call_instantiation_status(
    root_module: &Module,
    module_import_path: &[String],
    function: &FunctionDecl,
    function_bindings: &FunctionTypeBindings,
    enum_bindings: &EnumTypeBindings,
    struct_bindings: &StructTypeBindings,
) -> PublicFunctionCallInstantiations {
    let local_names =
        dependency_imported_local_names(root_module, module_import_path, function.name.as_str());
    if local_names.is_empty() {
        return PublicFunctionCallInstantiations::none();
    }

    let root_bindings = collect_root_value_type_bindings(root_module);
    let mut context = InstantiationScanContext::new(
        &local_names,
        function,
        function_bindings,
        enum_bindings,
        struct_bindings,
    );
    scan_root_module_items(
        root_module,
        &root_bindings,
        &mut context,
        |_| true,
        |_| true,
    );
    PublicFunctionCallInstantiations::from_context(context)
}

pub(super) fn collect_local_function_call_instantiations(
    root_module: &Module,
    function: &FunctionDecl,
    function_bindings: &FunctionTypeBindings,
    enum_bindings: &EnumTypeBindings,
    struct_bindings: &StructTypeBindings,
) -> Vec<PublicFunctionCallInstantiation> {
    let local_names = BTreeSet::from([function.name.clone()]);
    let root_bindings = collect_root_value_type_bindings(root_module);
    let mut context = InstantiationScanContext::new(
        &local_names,
        function,
        function_bindings,
        enum_bindings,
        struct_bindings,
    );
    // A method of a generic block is one body per instantiation, and this pass
    // has no block substitutions: scanning it would read the method's type
    // parameters as if they were the callee's arguments. The backend discovers
    // that instantiation from the block's own instantiations instead.
    scan_root_module_items(
        root_module,
        &root_bindings,
        &mut context,
        |function| function.generics.is_empty(),
        |item| match &item.kind {
            ItemKind::Impl(impl_block) => impl_block.generics.is_empty(),
            ItemKind::Extend(extend_block) => extend_block.generics.is_empty(),
            _ => true,
        },
    );
    let (_, instantiations) = context.finish();
    instantiations
}

fn scan_root_module_items(
    root_module: &Module,
    root_bindings: &ValueTypeBindings,
    context: &mut InstantiationScanContext<'_>,
    should_scan_function: impl Fn(&FunctionDecl) -> bool,
    should_scan_item: impl Fn(&Item) -> bool,
) {
    for item in &root_module.items {
        if should_scan_root_item(item, &should_scan_function, &should_scan_item) {
            collect_dependency_generic_function_instantiations_from_item(
                item,
                root_bindings,
                context,
            );
        }
    }
}

fn should_scan_root_item(
    item: &Item,
    should_scan_function: &impl Fn(&FunctionDecl) -> bool,
    should_scan_item: &impl Fn(&Item) -> bool,
) -> bool {
    match &item.kind {
        ItemKind::Function(function) => should_scan_function(function),
        _ => should_scan_item(item),
    }
}

pub(super) fn collect_specialized_body_call_instantiations_for_local_names(
    caller_function: &FunctionDecl,
    target_function: &FunctionDecl,
    local_names: &BTreeSet<String>,
    caller_substitutions: &TypeSubstitutions,
    function_bindings: &FunctionTypeBindings,
    enum_bindings: &EnumTypeBindings,
    struct_bindings: &StructTypeBindings,
) -> Vec<PublicFunctionCallInstantiation> {
    let Some(body) = &caller_function.body else {
        return Vec::new();
    };
    let mut bindings = ValueTypeBindings::new();
    collect_function_param_type_bindings_with_substitutions(
        caller_function,
        caller_substitutions,
        &mut bindings,
    );
    let mut context = InstantiationScanContext::new_with_type_substitutions(
        local_names,
        target_function,
        function_bindings,
        enum_bindings,
        struct_bindings,
        caller_substitutions,
    );
    collect_dependency_generic_function_instantiations_from_block(
        body,
        &mut bindings,
        &mut context,
        None,
        None,
    );
    let (_, instantiations) = context.finish();
    instantiations
        .into_iter()
        .map(|instantiation| instantiation.resolved_through(caller_substitutions))
        .collect()
}

#[cfg(test)]
#[path = "instantiations_arrays_tests.rs"]
mod array_tests;
#[cfg(test)]
#[path = "instantiations_context_tests.rs"]
mod context_tests;
#[cfg(test)]
#[path = "instantiations_entrypoints_tests.rs"]
mod entrypoint_tests;
#[cfg(test)]
#[path = "instantiations_expressions_tests.rs"]
mod expression_tests;
#[cfg(test)]
#[path = "instantiations_patterns_tests.rs"]
mod pattern_tests;
