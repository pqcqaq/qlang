use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{FunctionDecl, Module};

use super::enum_bindings::{
    EnumTypeBindings, collect_local_enum_type_bindings,
    collect_root_call_enum_type_bindings_with_specializations,
    collect_specialization_enum_type_bindings,
};
use super::function_bindings::{FunctionTypeBindings, collect_local_function_type_bindings};
use super::instantiations;
use super::specialization_function_bindings::{
    collect_root_call_function_type_bindings, collect_specialization_function_type_bindings,
};
use super::specialized_forwarders::{
    SpecializedForwarderRenderContext, has_complete_generic_substitutions, specialized_call_rewrite,
};
use super::struct_bindings::{
    StructTypeBindings, collect_local_struct_type_bindings,
    collect_root_call_struct_type_bindings_with_specializations,
    collect_specialization_struct_type_bindings,
};
use super::substitutions::TypeSubstitutions;
use super::{
    HelperForwarder, PublicFunctionSpecializationRender, RenderedPublicFunctionSpecializations,
    SourceRewrite, SpecializationGap, SpecializationModule, supports_local_function_specialization,
    supports_public_function_specialization,
};

#[cfg(test)]
pub(crate) fn render_public_function_specializations(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
    root_module: &Module,
    dependency_module: &Module,
    rendered_specializations: &mut BTreeSet<String>,
) -> Option<RenderedPublicFunctionSpecializations> {
    match render_public_function_specialization_status(
        module_import_path,
        function,
        contents,
        root_module,
        dependency_module,
        rendered_specializations,
    ) {
        PublicFunctionSpecializationRender::Rendered(rendered) => Some(rendered),
        PublicFunctionSpecializationRender::NotCalled
        | PublicFunctionSpecializationRender::Unsupported(_) => None,
    }
}

#[cfg(test)]
pub(crate) fn render_public_function_specialization_status(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
    root_module: &Module,
    dependency_module: &Module,
    rendered_specializations: &mut BTreeSet<String>,
) -> PublicFunctionSpecializationRender {
    render_public_function_specialization_status_with_context(
        module_import_path,
        function,
        contents,
        root_module,
        dependency_module,
        &[],
        &[],
        rendered_specializations,
    )
}

pub(crate) fn render_public_function_specialization_status_with_context(
    module_import_path: &[String],
    function: &FunctionDecl,
    contents: &str,
    root_module: &Module,
    dependency_module: &Module,
    specialization_modules: &[SpecializationModule<'_>],
    imported_name_modules: &[SpecializationModule<'_>],
    rendered_specializations: &mut BTreeSet<String>,
) -> PublicFunctionSpecializationRender {
    if !supports_public_function_specialization(function) || function.body.is_none() {
        return PublicFunctionSpecializationRender::Unsupported(SpecializationGap::SignatureShape);
    }
    let dependency_function_bindings =
        collect_specialization_function_type_bindings(dependency_module, specialization_modules);
    let dependency_enum_bindings =
        collect_specialization_enum_type_bindings(dependency_module, specialization_modules);
    let dependency_struct_bindings =
        collect_specialization_struct_type_bindings(dependency_module, specialization_modules);
    let root_function_bindings = collect_root_call_function_type_bindings(
        root_module,
        module_import_path,
        dependency_module,
    );
    let root_enum_bindings = collect_root_call_enum_type_bindings_with_specializations(
        root_module,
        module_import_path,
        dependency_module,
        specialization_modules,
    );
    let root_struct_bindings = collect_root_call_struct_type_bindings_with_specializations(
        root_module,
        module_import_path,
        dependency_module,
        specialization_modules,
    );
    let call_instantiations = instantiations::collect_public_function_call_instantiation_status(
        root_module,
        module_import_path,
        function,
        &root_function_bindings,
        &root_enum_bindings,
        &root_struct_bindings,
    );
    if !call_instantiations.saw_call {
        return PublicFunctionSpecializationRender::NotCalled;
    }
    let unbound_generic = crate::dependency_generic_bridge::first_unbound_generic(
        function,
        call_instantiations
            .instantiations
            .iter()
            .map(|instantiation| &instantiation.substitutions),
    );
    let site = SpecializationRenderSite {
        module_import_path,
        function,
        contents,
        specialization_module: dependency_module,
        function_bindings: &dependency_function_bindings,
        enum_bindings: &dependency_enum_bindings,
        struct_bindings: &dependency_struct_bindings,
        specialization_modules,
        imported_name_modules,
    };
    match render_function_specializations(
        &site,
        call_instantiations.instantiations,
        rendered_specializations,
    ) {
        Some(rendered) => PublicFunctionSpecializationRender::Rendered(rendered),
        None => {
            PublicFunctionSpecializationRender::Unsupported(SpecializationGap::UnboundGeneric {
                generic: unbound_generic,
            })
        }
    }
}

pub(crate) fn render_local_function_specializations(
    function: &FunctionDecl,
    contents: &str,
    root_module: &Module,
    rendered_specializations: &mut BTreeSet<String>,
) -> Option<RenderedPublicFunctionSpecializations> {
    if !supports_local_function_specialization(function) || function.body.is_none() {
        return None;
    }
    let module_import_path = root_module
        .package
        .as_ref()
        .map(|package| package.path.segments.as_slice())
        .unwrap_or(&[]);
    let call_instantiations = instantiations::collect_local_function_call_instantiations(
        root_module,
        function,
        &collect_local_function_type_bindings(root_module),
        &collect_local_enum_type_bindings(root_module),
        &collect_local_struct_type_bindings(root_module),
    );
    let function_bindings = collect_local_function_type_bindings(root_module);
    let enum_bindings = collect_local_enum_type_bindings(root_module);
    let struct_bindings = collect_local_struct_type_bindings(root_module);
    let site = SpecializationRenderSite {
        module_import_path,
        function,
        contents,
        specialization_module: root_module,
        function_bindings: &function_bindings,
        enum_bindings: &enum_bindings,
        struct_bindings: &struct_bindings,
        specialization_modules: &[],
        imported_name_modules: &[],
    };
    render_function_specializations(&site, call_instantiations, rendered_specializations)
}

/// The module, function and type-binding environment a public function
/// specialization renders in.
///
/// Every render step below needs the same environment; assembling it once keeps
/// the steps from growing another positional argument each time a binding table
/// is added.
///
/// 一次泛型特化渲染所需的只读环境。
///
/// 这些字段此前作为位置参数逐个下传，渲染每多一步就多一个参数；改成在调用点
/// 组装一次，内部各步骤共享同一份视图，也避免顺序传参时错位。
struct SpecializationRenderSite<'a> {
    module_import_path: &'a [String],
    function: &'a FunctionDecl,
    contents: &'a str,
    specialization_module: &'a Module,
    function_bindings: &'a FunctionTypeBindings,
    enum_bindings: &'a EnumTypeBindings,
    struct_bindings: &'a StructTypeBindings,
    specialization_modules: &'a [SpecializationModule<'a>],
    imported_name_modules: &'a [SpecializationModule<'a>],
}

fn render_function_specializations(
    site: &SpecializationRenderSite<'_>,
    call_instantiations: Vec<instantiations::PublicFunctionCallInstantiation>,
    rendered_specializations: &mut BTreeSet<String>,
) -> Option<RenderedPublicFunctionSpecializations> {
    if call_instantiations.is_empty() {
        return None;
    }
    let concrete_instantiations =
        collect_complete_concrete_instantiations(site.function, &call_instantiations)?;
    let mut helper_forwarders = BTreeMap::new();
    let declarations = render_concrete_forwarder_declarations(
        site,
        &concrete_instantiations,
        rendered_specializations,
        &mut helper_forwarders,
    )?;
    let call_rewrites =
        render_call_rewrites(site.module_import_path, site.function, call_instantiations);

    Some(RenderedPublicFunctionSpecializations {
        declarations: declarations.join("\n\n"),
        call_rewrites,
        helper_forwarders,
    })
}

fn collect_complete_concrete_instantiations(
    function: &FunctionDecl,
    call_instantiations: &[instantiations::PublicFunctionCallInstantiation],
) -> Option<BTreeSet<TypeSubstitutions>> {
    let mut concrete_instantiations = BTreeSet::new();
    for instantiation in call_instantiations {
        if !has_complete_generic_substitutions(function, &instantiation.substitutions) {
            return None;
        }
        concrete_instantiations.insert(instantiation.substitutions.clone());
    }
    Some(concrete_instantiations)
}

fn render_concrete_forwarder_declarations(
    site: &SpecializationRenderSite<'_>,
    concrete_instantiations: &BTreeSet<TypeSubstitutions>,
    rendered_specializations: &mut BTreeSet<String>,
    helper_forwarders: &mut BTreeMap<String, HelperForwarder>,
) -> Option<Vec<String>> {
    let mut declarations = Vec::new();
    let mut forwarder_context = SpecializedForwarderRenderContext::new(
        site.function_bindings,
        site.enum_bindings,
        site.struct_bindings,
        site.specialization_modules,
        site.imported_name_modules,
        rendered_specializations,
        helper_forwarders,
        &mut declarations,
    );
    for substitutions in concrete_instantiations {
        forwarder_context.render_public_function_specialized_forwarder(
            site.module_import_path,
            site.function,
            site.contents,
            site.specialization_module,
            substitutions,
        )?;
    }
    Some(declarations)
}

fn render_call_rewrites(
    module_import_path: &[String],
    function: &FunctionDecl,
    call_instantiations: Vec<instantiations::PublicFunctionCallInstantiation>,
) -> Vec<SourceRewrite> {
    call_instantiations
        .into_iter()
        .map(|instantiation| {
            specialized_call_rewrite(
                module_import_path,
                function,
                &instantiation.substitutions,
                instantiation.callee_span,
            )
        })
        .collect()
}
