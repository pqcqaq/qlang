//! Name resolution: bindings in scope and which value/type each expression refers to.
//!
//! [`resolve_module`] walks an HIR module and returns a [`ResolutionMap`]; later passes
//! query it instead of re-deriving names.

mod ids;
mod resolver;

pub use ids::ScopeId;
pub use resolver::resolve_module;

mod binding;
mod graph;
mod map;
mod resolution;

pub use binding::{
    BuiltinType, GenericBinding, ImportBinding, NamedTypeBinding, NamedValueBinding, ParamBinding,
};
pub use graph::{Scope, ScopeGraph, ScopeKind};
pub use map::ResolutionMap;
pub use resolution::{TypeResolution, ValueResolution};
