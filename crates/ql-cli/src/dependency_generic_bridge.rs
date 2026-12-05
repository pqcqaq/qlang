use ql_ast::{FunctionDecl, Module, Param, Visibility};

mod call_args;
mod call_inference;
mod call_spans;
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

/// The first type parameter of a function that no instantiation binds.
///
/// Only used to explain a [`SpecializationGap::UnboundGeneric`].
pub(crate) fn first_unbound_generic<'a>(
    function: &FunctionDecl,
    instantiations: impl IntoIterator<Item = &'a std::collections::BTreeMap<String, String>>,
) -> String {
    let instantiations = instantiations.into_iter().collect::<Vec<_>>();
    function
        .generics
        .iter()
        .find(|generic| {
            instantiations
                .iter()
                .all(|substitutions| !substitutions.contains_key(&generic.name))
        })
        .map(|generic| generic.name.clone())
        .or_else(|| {
            function
                .generics
                .first()
                .map(|generic| generic.name.clone())
        })
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) use self::specializations::render_public_function_specializations;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceRewrite {
    pub span: ql_span::Span,
    pub replacement: String,
}

/// One declaration a copied generic body needs so a bare-name helper call
/// resolves in the consuming package.
///
/// The kind matters because the passes that publish the same symbol overlap: a
/// public helper of an imported module is already exported by the non-generic
/// forwarder pass, and a C entry point is copied by the extern pass, while the
/// bare name itself is what the pasted body spells and therefore still has to
/// be bound.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum HelperForwarder {
    /// A complete local definition copied from the dependency (a private
    /// helper): emitted as-is, it collides only on its bare name.
    Definition(String),
    /// The bare `extern "c"` declaration of a C entry point, which the extern
    /// pass copies when the consumer imports the name.
    ExternDeclaration(String),
    /// The export symbol's declaration plus the `const` alias that binds the
    /// bare name. An empty declaration means another helper already rendered
    /// the same symbol's declaration, so only the alias is new.
    Export {
        declaration: String,
        local_alias: String,
    },
}

impl HelperForwarder {
    /// Renders the text to add, or `None` when another pass already declares it.
    ///
    /// `imported` says the consuming module imports the helper's module, so the
    /// non-generic forwarder pass emitted the export declaration;
    /// `export_declaration_emitted` says this module's own forwarder pass really
    /// did (it can skip a symbol it cannot render).
    pub(crate) fn render(
        &self,
        imported: bool,
        export_declaration_emitted: bool,
    ) -> Option<String> {
        match self {
            Self::Definition(text) => Some(text.clone()),
            Self::ExternDeclaration(text) => (!imported).then(|| text.clone()),
            Self::Export {
                declaration,
                local_alias,
            } => Some(
                if imported || export_declaration_emitted || declaration.is_empty() {
                    local_alias.clone()
                } else {
                    format!("{declaration}\n\n{local_alias}")
                },
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenderedPublicFunctionSpecializations {
    pub declarations: String,
    pub call_rewrites: Vec<SourceRewrite>,
    /// Forwarders for the concrete helpers the copied bodies call, keyed by the
    /// bare name the copied body spells. They are not part of
    /// [`Self::declarations`] because a specialization is registered under a
    /// qualified symbol while these are real root-module definitions.
    pub helper_forwarders: std::collections::BTreeMap<String, HelperForwarder>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PublicFunctionSpecializationRender {
    NotCalled,
    Unsupported(SpecializationGap),
    Rendered(RenderedPublicFunctionSpecializations),
}

/// Why a generic dependency function could not be specialized into the consumer.
///
/// The gap is reported instead of a bare "not implemented yet" so the
/// diagnostic can say which part of the shape is out of reach: a missing call
/// site, or a type parameter no call site binds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpecializationGap {
    /// The signature shape the specializer cannot copy at all (`extern`, `async`,
    /// `unsafe`, a `where` clause, a method receiver).
    SignatureShape,
    /// Calls exist but not one of them binds every type parameter.
    UnboundGeneric { generic: String },
}

impl std::fmt::Display for SpecializationGap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignatureShape => formatter
                .write_str("only a plain `pub fn` with regular parameters can be specialized"),
            Self::UnboundGeneric { generic } => write!(
                formatter,
                "no call site binds the type parameter `{generic}`: annotate the binding with the generic return type, or pass a value whose type mentions it"
            ),
        }
    }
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
