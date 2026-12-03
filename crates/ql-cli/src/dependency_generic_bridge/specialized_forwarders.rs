use std::collections::{BTreeMap, BTreeSet};

use ql_ast::{FunctionDecl, ItemKind, Module};

use super::call_spans::collect_named_callees;
use super::enum_bindings::EnumTypeBindings;
use super::function_bindings::{FunctionTypeBindings, dependency_imported_local_names};
use super::instantiations;
use super::rendering::{
    apply_specialized_body_rewrites, dependency_public_function_specialized_local_forwarder_name,
    render_dependency_bridge_generic_params_with_substitutions,
    render_dependency_bridge_param_list_with_substitutions,
    render_dependency_bridge_return_suffix_with_substitutions, replace_generic_identifiers,
    span_text,
};
use super::struct_bindings::StructTypeBindings;
use super::{
    SourceRewrite, SpecializationModule, supports_local_function_specialization,
    supports_public_function_specialization,
};
use crate::dependency_bridge_names::{
    render_imported_dependency_public_function_forwarder,
    supports_dependency_public_function_import_bridge,
};

pub(super) struct SpecializedForwarderRenderContext<'a, 'm> {
    function_bindings: &'a FunctionTypeBindings,
    enum_bindings: &'a EnumTypeBindings,
    struct_bindings: &'a StructTypeBindings,
    rendered_specializations: &'a mut BTreeSet<String>,
    helper_forwarders: &'a mut BTreeMap<String, String>,
    declarations: &'a mut Vec<String>,
    specialization_modules: &'a [SpecializationModule<'m>],
}

impl<'a, 'm> SpecializedForwarderRenderContext<'a, 'm> {
    pub(super) fn new(
        function_bindings: &'a FunctionTypeBindings,
        enum_bindings: &'a EnumTypeBindings,
        struct_bindings: &'a StructTypeBindings,
        specialization_modules: &'a [SpecializationModule<'m>],
        rendered_specializations: &'a mut BTreeSet<String>,
        helper_forwarders: &'a mut BTreeMap<String, String>,
        declarations: &'a mut Vec<String>,
    ) -> Self {
        Self {
            function_bindings,
            enum_bindings,
            struct_bindings,
            rendered_specializations,
            helper_forwarders,
            declarations,
            specialization_modules,
        }
    }

    pub(super) fn render_public_function_specialized_forwarder(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
        substitutions: &BTreeMap<String, String>,
    ) -> Option<()> {
        let params = render_dependency_bridge_param_list_with_substitutions(
            function,
            contents,
            substitutions,
        );
        let return_suffix = render_dependency_bridge_return_suffix_with_substitutions(
            function,
            contents,
            substitutions,
        );
        let specialized_name = dependency_public_function_specialized_local_forwarder_name(
            module_import_path,
            &function.name,
            function,
            substitutions,
        );
        if !self
            .rendered_specializations
            .insert(specialized_name.clone())
        {
            return Some(());
        }

        let body_call_rewrites = self.collect_specialized_body_call_rewrites(
            module_import_path,
            function,
            contents,
            specialization_module,
            substitutions,
        )?;

        self.collect_specialized_body_helper_forwarders(
            module_import_path,
            function,
            contents,
            specialization_module,
        );

        let body = render_specialized_forwarder_body(
            function,
            contents,
            substitutions,
            &body_call_rewrites,
        )?;
        let generic_params =
            render_dependency_bridge_generic_params_with_substitutions(function, substitutions);

        self.declarations.push(format!(
            "fn {specialized_name}{generic_params}({params}){return_suffix} {body}"
        ));
        Some(())
    }

    /// Forwards the concrete (non-generic) helpers a copied body calls.
    ///
    /// A specialized forwarder pastes the dependency function's body into the
    /// consuming package, so every plain name that body calls has to resolve
    /// there. Rewriting the calls to other generic functions is handled by
    /// [`Self::collect_specialized_body_call_rewrites`]; a body that only calls
    /// concrete helpers of its own package (`vec_alloc`, `vec_release`) is
    /// otherwise unrenderable in the consumer. Those helpers are already
    /// exported by the dependency library as `__ql_bridge_<module>_<symbol>`,
    /// so re-declaring one as an `extern "c" fn` plus a `const <name>` alias
    /// makes the unqualified call in the copied body resolve.
    ///
    /// Only symbols the consuming module does not already have matter: a name the
    /// root imports by its bare name is already declared by the non-generic
    /// forwarder branch, and a root-level definition of the same name wins.
    fn collect_specialized_body_helper_forwarders(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
    ) {
        let Some(body) = function.body.as_ref() else {
            return;
        };
        for callee in collect_named_callees(body) {
            if self.helper_forwarders.contains_key(&callee.name) {
                continue;
            }
            if let Some(helper) = concrete_package_helper(specialization_module, &callee.name) {
                if let Some(forwarder) = render_imported_dependency_public_function_forwarder(
                    module_import_path,
                    helper,
                    contents,
                ) {
                    self.helper_forwarders.insert(callee.name, forwarder);
                }
                continue;
            }
            if let Some(declaration) =
                concrete_package_extern_declaration(specialization_module, &callee.name, contents)
            {
                self.helper_forwarders.insert(callee.name, declaration);
            }
        }
    }

    fn collect_specialized_body_call_rewrites(
        &mut self,
        module_import_path: &[String],
        function: &FunctionDecl,
        contents: &str,
        specialization_module: &Module,
        substitutions: &BTreeMap<String, String>,
    ) -> Option<Vec<SourceRewrite>> {
        let mut body_call_rewrites = Vec::new();
        self.collect_specialized_body_call_rewrites_for_targets(
            module_import_path,
            function,
            contents,
            specialization_module,
            substitutions,
            &mut body_call_rewrites,
        )?;
        Some(body_call_rewrites)
    }

    fn collect_specialized_body_call_rewrites_for_targets(
        &mut self,
        caller_module_import_path: &[String],
        caller_function: &FunctionDecl,
        caller_contents: &str,
        caller_module: &Module,
        caller_substitutions: &BTreeMap<String, String>,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()> {
        for target in specialized_body_call_targets(
            caller_module_import_path,
            caller_contents,
            caller_module,
            self.specialization_modules,
        ) {
            let instantiations =
                instantiations::collect_specialized_body_call_instantiations_for_local_names(
                    caller_function,
                    target.callee,
                    &target.local_names,
                    caller_substitutions,
                    self.function_bindings,
                    self.enum_bindings,
                    self.struct_bindings,
                );
            self.render_specialized_body_call_rewrites_for_callee(
                target,
                instantiations,
                body_call_rewrites,
            )?;
        }
        Some(())
    }

    fn render_specialized_body_call_rewrites_for_callee<I>(
        &mut self,
        target: SpecializedBodyCallTarget<'_>,
        instantiations: I,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()>
    where
        I: IntoIterator<Item = instantiations::PublicFunctionCallInstantiation>,
    {
        for instantiation in instantiations {
            self.render_specialized_body_call_rewrite(
                target.clone(),
                instantiation,
                body_call_rewrites,
            )?;
        }
        Some(())
    }

    fn render_specialized_body_call_rewrite(
        &mut self,
        target: SpecializedBodyCallTarget<'_>,
        instantiation: instantiations::PublicFunctionCallInstantiation,
        body_call_rewrites: &mut Vec<SourceRewrite>,
    ) -> Option<()> {
        if !has_complete_generic_substitutions(target.callee, &instantiation.substitutions) {
            return None;
        }
        self.render_public_function_specialized_forwarder(
            target.module_import_path,
            target.callee,
            target.contents,
            target.module,
            &instantiation.substitutions,
        )?;
        body_call_rewrites.push(specialized_call_rewrite(
            target.module_import_path,
            target.callee,
            &instantiation.substitutions,
            instantiation.callee_span,
        ));
        Some(())
    }
}

#[derive(Clone)]
struct SpecializedBodyCallTarget<'a> {
    module_import_path: &'a [String],
    contents: &'a str,
    module: &'a Module,
    callee: &'a FunctionDecl,
    local_names: BTreeSet<String>,
}

fn specialized_body_call_targets<'target, 'modules>(
    module_import_path: &'target [String],
    contents: &'target str,
    module: &'target Module,
    specialization_modules: &[SpecializationModule<'modules>],
) -> Vec<SpecializedBodyCallTarget<'target>>
where
    'modules: 'target,
{
    let mut targets = same_module_specialized_call_targets(module_import_path, contents, module);
    targets.extend(imported_specialized_call_targets(
        module,
        specialization_modules,
    ));
    targets
}

fn same_module_specialized_call_targets<'a>(
    module_import_path: &'a [String],
    contents: &'a str,
    module: &'a Module,
) -> Vec<SpecializedBodyCallTarget<'a>> {
    specializable_functions(module, supports_local_function_specialization)
        .map(|callee| SpecializedBodyCallTarget {
            module_import_path,
            contents,
            module,
            callee,
            local_names: BTreeSet::from([callee.name.clone()]),
        })
        .collect()
}

fn imported_specialized_call_targets<'target, 'modules>(
    caller_module: &Module,
    specialization_modules: &[SpecializationModule<'modules>],
) -> Vec<SpecializedBodyCallTarget<'target>>
where
    'modules: 'target,
{
    let mut targets = Vec::new();
    for target_module in specialization_modules.iter().copied() {
        for callee in specializable_functions(
            target_module.module,
            supports_public_function_specialization,
        ) {
            let local_names = dependency_imported_local_names(
                caller_module,
                target_module.module_import_path,
                callee.name.as_str(),
            );
            if local_names.is_empty() {
                continue;
            }
            targets.push(SpecializedBodyCallTarget {
                module_import_path: target_module.module_import_path,
                contents: target_module.contents,
                module: target_module.module,
                callee,
                local_names,
            });
        }
    }
    targets
}

fn specializable_functions<'a>(
    module: &'a Module,
    supports: impl Fn(&FunctionDecl) -> bool + 'a,
) -> impl Iterator<Item = &'a FunctionDecl> + 'a {
    module
        .items
        .iter()
        .filter_map(|item| match &item.kind {
            ql_ast::ItemKind::Function(function) => Some(function),
            _ => None,
        })
        .filter(move |function| supports(function) && function.body.is_some())
}

/// The concrete public helper a copied generic body may call by its bare name.
///
/// The lookup is deliberately restricted to what the dependency library really
/// exports: a public function with no generics, no `extern` ABI and no
/// method receiver, which is exactly the shape the export-wrapper pass turns
/// into `extern "c" pub fn __ql_bridge_<module>_<symbol>`.
fn concrete_package_helper<'a>(module: &'a Module, name: &str) -> Option<&'a FunctionDecl> {
    module.items.iter().find_map(|item| match &item.kind {
        ItemKind::Function(function)
            if function.name == name
                && supports_dependency_public_function_import_bridge(function)
                && function.body.is_some() =>
        {
            Some(function)
        }
        _ => None,
    })
}

/// The `extern "c"` declaration of a C entry point the copied body calls.
///
/// A package declares its C entry points as `extern "c" pub fn exit(code: Int)`
/// or inside an `extern "c" { .. }` block, and its generic bodies call them by
/// the bare name. The export-wrapper pass skips declarations with an ABI, so a
/// copied body has no exported symbol to reach: the plain declaration has to be
/// re-emitted in the consuming package. The `pub` is dropped so the consumer
/// only gets the linkage, not a new exported name.
fn concrete_package_extern_declaration(
    module: &Module,
    name: &str,
    contents: &str,
) -> Option<String> {
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(function)
                if function.name == name && function.abi.as_deref() == Some("c") =>
            {
                let declaration = span_text(contents, item.span)
                    .trim()
                    .replace("\"c\" pub fn ", "\"c\" fn ");
                return Some(declaration);
            }
            ItemKind::ExternBlock(extern_block) => {
                for function in &extern_block.functions {
                    if function.name == name {
                        // The function's own span already starts at `fn`, so the
                        // declaration is the ABI prefix in front of that text, not
                        // the prefix plus a second `fn` keyword.
                        let text = span_text(contents, function.span);
                        let signature = text.trim().strip_prefix("pub ").unwrap_or(text.trim());
                        let mut declaration = String::from("extern \"c\" ");
                        declaration.push_str(signature);
                        return Some(declaration);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn render_specialized_forwarder_body(
    function: &FunctionDecl,
    contents: &str,
    substitutions: &BTreeMap<String, String>,
    body_call_rewrites: &[SourceRewrite],
) -> Option<String> {
    let body_span = function.body.as_ref()?.span;
    let body_source = span_text(contents, body_span);
    let leading_trim = body_source.len() - body_source.trim_start().len();
    let body_start = body_span.start + leading_trim;
    let body = apply_specialized_body_rewrites(body_source.trim(), body_start, body_call_rewrites);
    Some(replace_generic_identifiers(&body, substitutions))
}

pub(super) fn has_complete_generic_substitutions(
    function: &FunctionDecl,
    substitutions: &BTreeMap<String, String>,
) -> bool {
    function
        .generics
        .iter()
        .all(|generic| substitutions.contains_key(&generic.name))
}

pub(super) fn specialized_call_rewrite(
    module_import_path: &[String],
    function: &FunctionDecl,
    substitutions: &BTreeMap<String, String>,
    span: ql_span::Span,
) -> SourceRewrite {
    SourceRewrite {
        span,
        replacement: dependency_public_function_specialized_local_forwarder_name(
            module_import_path,
            &function.name,
            function,
            substitutions,
        ),
    }
}

#[cfg(test)]
#[path = "specialized_forwarders_tests.rs"]
mod specialized_forwarders_tests;
