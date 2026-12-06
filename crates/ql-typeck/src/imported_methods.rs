//! Methods a package defines for one of its types, as seen through a type import.
//!
//! `use dep.Bag` (the type alone) brings `dep`'s public `impl Bag`/`extend Bag`
//! methods into member resolution. The method table is built from dependency
//! interface artifacts (`dep.qi`) by `ql-analysis` and handed to the type checker,
//! so this module only holds the data and the lookup, not the AST walking.
//!
//! The table deliberately keeps private methods: a call to one still has to be a
//! diagnostic, and "private" is a better message than "unknown member".

use std::collections::BTreeMap;

use ql_ast::ReceiverKind;
use ql_resolve::BuiltinType;

use crate::types::Ty;

/// Where an imported method was declared, for candidate lists in diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedMethodOrigin {
    /// The type the method extends, spelled as the consumer imports it (`dep.Bag`).
    pub type_path: String,
    /// The package that declares the type and the method.
    pub package: String,
    /// The interface's source path for the declaring module.
    pub source_path: String,
    /// 1-based line of the method's name.
    pub line: usize,
}

/// One `impl`/`extend` method of an imported type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedMethod {
    pub name: String,
    /// `None` for an associated function, which member access does not reach.
    pub receiver: Option<ReceiverKind>,
    /// Value parameters, receiver excluded.
    pub params: Vec<ImportedType>,
    /// Declared return type; `None` means the method returns `Void`.
    pub ret: Option<ImportedType>,
    pub is_public: bool,
    /// Names of the type's generic parameters, in declaration order, so the
    /// receiver's type arguments can be substituted into signatures.
    pub type_generics: Vec<String>,
    pub origin: ImportedMethodOrigin,
}

/// A type as written in an interface window, lowered without the consumer's
/// name resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportedType {
    /// A spelling the interface layer could not resolve; the checker treats it
    /// as `Unknown`, which is compatible with everything.
    Unknown,
    Builtin(BuiltinType),
    TypePath {
        path: String,
        args: Vec<ImportedType>,
    },
    Generic(String),
    Array {
        element: Box<ImportedType>,
        len: Option<usize>,
    },
    Pointer {
        is_const: bool,
        inner: Box<ImportedType>,
    },
    Tuple(Vec<ImportedType>),
    Callable {
        params: Vec<ImportedType>,
        ret: Box<ImportedType>,
    },
}

impl ImportedType {
    /// Lower to a [`Ty`] for the consumer. Type parameters are substituted from
    /// `bindings`; anything still generic is erased to `Unknown` because the
    /// consumer's call site has no way to name it.
    pub fn to_ty(&self, bindings: &BTreeMap<String, Ty>) -> Ty {
        match self {
            Self::Unknown => Ty::Unknown,
            Self::Builtin(builtin) => Ty::Builtin(*builtin),
            Self::TypePath { path, args } => Ty::Import {
                path: path.clone(),
                args: args.iter().map(|arg| arg.to_ty(bindings)).collect(),
            },
            Self::Generic(name) => bindings.get(name).cloned().unwrap_or(Ty::Unknown),
            Self::Array { element, len } => Ty::Array {
                element: Box::new(element.to_ty(bindings)),
                len: match len {
                    Some(len) => crate::types::TyArrayLen::Known(*len),
                    // An unresolvable length must stay compatible with every
                    // concrete one; that is what the generic length form is for.
                    None => crate::types::TyArrayLen::Generic(String::from("__imported_len")),
                },
            },
            Self::Pointer { is_const, inner } => Ty::Pointer {
                is_const: *is_const,
                inner: Box::new(inner.to_ty(bindings)),
            },
            Self::Tuple(elements) => Ty::Tuple(
                elements
                    .iter()
                    .map(|element| element.to_ty(bindings))
                    .collect(),
            ),
            Self::Callable { params, ret } => Ty::Callable {
                params: params.iter().map(|param| param.to_ty(bindings)).collect(),
                ret: Box::new(ret.to_ty(bindings)),
            },
        }
    }
}

/// The methods every loaded dependency defines for its public types.
#[derive(Clone, Debug, Default)]
pub struct ImportedMethodTable {
    methods: BTreeMap<String, Vec<ImportedMethod>>,
}

/// What a member lookup on an imported type resolved to.
pub enum ImportedMemberSelection<'a> {
    /// Exactly one public method with that name.
    Method(&'a ImportedMethod),
    /// Several public methods with that name: an actionable diagnostic, never a
    /// silent pick.
    Ambiguous(Vec<&'a ImportedMethod>),
    /// Only non-public definitions with that name.
    Private(Vec<&'a ImportedMethod>),
    /// The type is known but defines no method of that name.
    NoSuchMethod,
    /// No dependency interface declared that type at all.
    UnknownType,
}

impl ImportedMethodTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.methods.is_empty()
    }

    /// Register a public type of a package so a type import can resolve against it.
    pub fn insert_type(&mut self, type_path: impl Into<String>) {
        self.methods.entry(type_path.into()).or_default();
    }

    pub fn push_method(&mut self, type_path: &str, method: ImportedMethod) {
        self.methods
            .entry(type_path.to_owned())
            .or_default()
            .push(method);
    }

    pub fn knows_type(&self, type_path: &str) -> bool {
        self.methods.contains_key(type_path)
    }

    /// Resolve a member access to the methods the imported type exposes.
    pub fn resolve_member(&self, type_path: &str, name: &str) -> ImportedMemberSelection<'_> {
        let Some(methods) = self.methods.get(type_path) else {
            return ImportedMemberSelection::UnknownType;
        };
        let mut public = Vec::new();
        let mut private = Vec::new();
        for method in methods {
            if method.name != name || method.receiver.is_none() {
                continue;
            }
            if method.is_public {
                public.push(method);
            } else {
                private.push(method);
            }
        }
        match (public.len(), private.len()) {
            (1, _) => ImportedMemberSelection::Method(public[0]),
            (0, 0) => ImportedMemberSelection::NoSuchMethod,
            (0, _) => ImportedMemberSelection::Private(private),
            _ => ImportedMemberSelection::Ambiguous(public),
        }
    }

    /// Methods recorded for `type_path`, in declaration order (tests and lookups).
    pub fn methods_for(&self, type_path: &str) -> &[ImportedMethod] {
        self.methods
            .get(type_path)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method(name: &str, is_public: bool) -> ImportedMethod {
        ImportedMethod {
            name: name.to_owned(),
            receiver: Some(ReceiverKind::Shared),
            params: Vec::new(),
            ret: None,
            is_public,
            type_generics: Vec::new(),
            origin: ImportedMethodOrigin {
                type_path: "dep.Bag".to_owned(),
                package: "dep".to_owned(),
                source_path: "dep/src/lib.ql".to_owned(),
                line: 1,
            },
        }
    }

    #[test]
    fn resolves_public_methods_and_keeps_private_ones_for_diagnostics() {
        let mut table = ImportedMethodTable::new();
        table.insert_type("dep.Bag");
        table.push_method("dep.Bag", method("len", true));
        table.push_method("dep.Bag", method("secret", false));

        assert!(matches!(
            table.resolve_member("dep.Bag", "len"),
            ImportedMemberSelection::Method(_)
        ));
        assert!(matches!(
            table.resolve_member("dep.Bag", "secret"),
            ImportedMemberSelection::Private(_)
        ));
        assert!(matches!(
            table.resolve_member("dep.Bag", "missing"),
            ImportedMemberSelection::NoSuchMethod
        ));
        assert!(matches!(
            table.resolve_member("dep.Other", "len"),
            ImportedMemberSelection::UnknownType
        ));
    }

    #[test]
    fn reports_duplicate_names_instead_of_picking_one() {
        let mut table = ImportedMethodTable::new();
        table.insert_type("dep.Bag");
        table.push_method("dep.Bag", method("push", true));
        table.push_method("dep.Bag", method("push", true));
        assert!(matches!(
            table.resolve_member("dep.Bag", "push"),
            ImportedMemberSelection::Ambiguous(candidates) if candidates.len() == 2
        ));
    }
}
