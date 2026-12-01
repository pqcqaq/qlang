//! Builtin receiver types an `extend` block may attach methods to.
//!
//! The bridge has to tell `extend String { pub fn size(self) -> Int }` from
//! `extend SomeStruct { ... }`: the second is a method of a public dependency
//! type and the public-type method pass already bridges it, while the first is a
//! method on a type the dependency does not own at all, so it can only cross the
//! package boundary as its own forwarder. ql-cli does not depend on ql-resolve,
//! so the names ql-resolve's `builtin_types()` declares are spelled here.

use ql_ast::{TypeExpr, TypeExprKind};

/// The names the resolver binds as builtin types.
pub(crate) const BUILTIN_TYPE_NAMES: [&str; 20] = [
    "Bool", "Char", "String", "Bytes", "Void", "Never", "Int", "UInt", "I8", "I16", "I32", "I64",
    "ISize", "U8", "U16", "U32", "U64", "USize", "F32", "F64",
];

/// The builtin type a bare type name spells, if it spells one.
pub(crate) fn builtin_type_name(name: &str) -> Option<&'static str> {
    BUILTIN_TYPE_NAMES
        .iter()
        .copied()
        .find(|builtin| *builtin == name)
}

/// The builtin type an `extend` target names, if it names one.
///
/// Only a bare builtin name counts: `extend Simd[Int]` is a generic
/// instantiation and `extend Vec` names whatever `Vec` means in the module, so
/// neither may be mistaken for a receiver type every package shares.
pub(crate) fn dependency_bridge_builtin_type_name(ty: &TypeExpr) -> Option<&'static str> {
    let TypeExprKind::Named { path, args } = &ty.kind else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    builtin_type_name(path.segments.last()?)
}
