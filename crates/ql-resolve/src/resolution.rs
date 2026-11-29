use ql_hir::{FunctionRef, ItemId, LocalId};

use crate::binding::{BuiltinType, GenericBinding, ImportBinding, ParamBinding};

/// Value-namespace bindings produced by the current best-effort resolver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueResolution {
    Local(LocalId),
    Param(ParamBinding),
    ArrayLengthGeneric(GenericBinding),
    SelfValue,
    Function(FunctionRef),
    Item(ItemId),
    Import(ImportBinding),
}

/// Type-namespace bindings produced by the current best-effort resolver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeResolution {
    Generic(GenericBinding),
    Builtin(BuiltinType),
    Item(ItemId),
    Import(ImportBinding),
}
