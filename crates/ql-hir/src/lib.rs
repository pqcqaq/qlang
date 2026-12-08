//! The lowered representation that later stages query by stable id.
//!
//! Item naming is resolved once during lowering, so typeck, MIR and analysis can
//! follow ids instead of re-walking the syntax tree.

mod body;
mod ids;
mod lower;
mod node;
pub mod wire;

pub use body::{
    Block, CallArg, Expr, ExprKind, Local, MatchArm, Pattern, PatternField, PatternKind, Stmt,
    StmtKind, StructLiteralField,
};
pub use ids::{BlockId, ExprId, ItemId, LocalId, PatternId, StmtId, TypeId};
pub use lower::lower_module;
pub use node::{
    ArrayLen, Enum, EnumVariant, Extend, ExternBlock, Field, Function, FunctionRef, GenericParam,
    Global, Impl, Item, ItemKind, Module, Param, PatternLoweringDiagnostic, ReceiverParam,
    RegularParam, Struct, Trait, Type, TypeAlias, TypeKind, VariantFields, WherePredicate,
};
