use std::collections::BTreeSet;

use ql_ast::FunctionDecl;
use ql_span::Span;

use super::enum_bindings::EnumTypeBindings;
use super::function_bindings::FunctionTypeBindings;
use super::rendering::replace_generic_identifiers;
use super::struct_bindings::StructTypeBindings;
use super::substitutions::TypeSubstitutions;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PublicFunctionCallInstantiation {
    pub(super) callee_span: Span,
    pub(super) substitutions: TypeSubstitutions,
}

impl PublicFunctionCallInstantiation {
    /// Resolves this call's substitutions through the caller body's own
    /// substitutions.
    ///
    /// Scanning a specialized body infers the callee's type arguments from the
    /// types the body mentions, and those mentions are spelled in the caller's
    /// generic parameters (`inner(count)` under
    /// `let got: *mut T = inner(count)` infers `inner`'s `T = "T"`). The
    /// caller's specialization is what makes them concrete, so every rendered
    /// substitution -- and every generic name nested inside one -- is replaced
    /// through it. Without this the caller renders `...__generic_T[T]`, a
    /// template the LLVM backend rejects.
    pub(super) fn resolved_through(&self, caller_substitutions: &TypeSubstitutions) -> Self {
        Self {
            callee_span: self.callee_span,
            substitutions: self
                .substitutions
                .iter()
                .map(|(generic, rendered)| {
                    (
                        generic.clone(),
                        replace_generic_identifiers(rendered, caller_substitutions),
                    )
                })
                .collect(),
        }
    }
}

pub(super) struct InstantiationScanContext<'a> {
    pub(super) local_names: &'a BTreeSet<String>,
    pub(super) target_function: &'a FunctionDecl,
    pub(super) function_bindings: &'a FunctionTypeBindings,
    pub(super) enum_bindings: &'a EnumTypeBindings,
    pub(super) struct_bindings: &'a StructTypeBindings,
    pub(super) type_substitutions: Option<&'a TypeSubstitutions>,
    saw_call: bool,
    instantiations: Vec<PublicFunctionCallInstantiation>,
}

impl<'a> InstantiationScanContext<'a> {
    pub(super) fn new(
        local_names: &'a BTreeSet<String>,
        target_function: &'a FunctionDecl,
        function_bindings: &'a FunctionTypeBindings,
        enum_bindings: &'a EnumTypeBindings,
        struct_bindings: &'a StructTypeBindings,
    ) -> Self {
        Self {
            local_names,
            target_function,
            function_bindings,
            enum_bindings,
            struct_bindings,
            type_substitutions: None,
            saw_call: false,
            instantiations: Vec::new(),
        }
    }

    pub(super) fn new_with_type_substitutions(
        local_names: &'a BTreeSet<String>,
        target_function: &'a FunctionDecl,
        function_bindings: &'a FunctionTypeBindings,
        enum_bindings: &'a EnumTypeBindings,
        struct_bindings: &'a StructTypeBindings,
        type_substitutions: &'a TypeSubstitutions,
    ) -> Self {
        Self {
            local_names,
            target_function,
            function_bindings,
            enum_bindings,
            struct_bindings,
            type_substitutions: Some(type_substitutions),
            saw_call: false,
            instantiations: Vec::new(),
        }
    }

    pub(super) fn mark_call_seen(&mut self) {
        self.saw_call = true;
    }

    pub(super) fn push_instantiation(
        &mut self,
        callee_span: Span,
        substitutions: TypeSubstitutions,
    ) {
        self.instantiations.push(PublicFunctionCallInstantiation {
            callee_span,
            substitutions,
        });
    }

    pub(super) fn finish(self) -> (bool, Vec<PublicFunctionCallInstantiation>) {
        (self.saw_call, self.instantiations)
    }
}
