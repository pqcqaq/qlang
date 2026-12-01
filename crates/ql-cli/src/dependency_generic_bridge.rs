use ql_ast::{FunctionDecl, Module, Param, Visibility};

mod call_args;
mod call_inference;
mod enum_bindings;
mod expr_inference;
mod function_bindings;
mod inferred_type_conversion;
mod inferred_type_predicates;
mod inferred_types;
mod instantiation_block_scanner;
mod instantiation_call_scanner;
mod instantiation_expr_scanner;
mod instantiation_scan_context;
mod instantiation_scanner;
mod instantiations;
mod rendering;
mod specialization_function_bindings;
mod specializations;
#[cfg(test)]
#[path = "dependency_generic_bridge/specializations_imports_tests.rs"]
mod specializations_imports_tests;
#[cfg(test)]
#[path = "dependency_generic_bridge/specializations_local_rewrites_tests.rs"]
mod specializations_local_rewrites_tests;
#[cfg(test)]
#[path = "dependency_generic_bridge/specializations_status_tests.rs"]
mod specializations_status_tests;
#[cfg(test)]
#[path = "dependency_generic_bridge/specializations_test_support.rs"]
mod specializations_test_support;
mod specialized_forwarders;
mod struct_bindings;
mod substitutions;
mod value_bindings;

pub(crate) use self::function_bindings::dependency_imported_bare_local_names;
pub(crate) use self::specializations::{
    render_local_function_specializations,
    render_public_function_specialization_status_with_context,
};

#[cfg(test)]
pub(crate) use self::specializations::render_public_function_specializations;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRewrite {
    pub span: ql_span::Span,
    pub replacement: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderedPublicFunctionSpecializations {
    pub declarations: String,
    pub call_rewrites: Vec<SourceRewrite>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicFunctionSpecializationRender {
    NotCalled,
    Unsupported,
    Rendered(RenderedPublicFunctionSpecializations),
}

#[derive(Clone, Copy)]
pub struct SpecializationModule<'a> {
    pub module_import_path: &'a [String],
    pub contents: &'a str,
    pub module: &'a Module,
}

pub fn supports_public_function_specialization(function: &FunctionDecl) -> bool {
    function.visibility == Visibility::Public && supports_local_function_specialization(function)
}

pub fn supports_local_function_specialization(function: &FunctionDecl) -> bool {
    function.abi.is_none()
        && !function.is_async
        && !function.is_unsafe
        && !function.generics.is_empty()
        && function.where_clause.is_empty()
        && function
            .params
            .iter()
            .all(|param| matches!(param, Param::Regular { .. }))
}
