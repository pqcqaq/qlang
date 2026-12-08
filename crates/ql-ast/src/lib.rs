//! The syntax tree produced by the parser, and nothing else.
//!
//! Every node carries a [`ql_span::Span`], and the arena-free shape keeps the
//! tree close to the source so diagnostics can point at it directly.

mod expr;
mod items;
mod literal;
mod path;
mod pattern;
mod stmt;
mod types;
pub mod wire;

pub use expr::{BinaryOp, CallArg, Expr, ExprKind, MatchArm, StructLiteralField, UnaryOp};
pub use items::{
    EnumDecl, EnumVariant, ExtendBlock, ExternBlock, FieldDecl, FunctionDecl, GenericParam,
    GlobalDecl, ImplBlock, Item, ItemKind, Module, PackageDecl, Param, ReceiverKind, StructDecl,
    TraitDecl, TypeAliasDecl, UseDecl, UseItem, VariantFields, Visibility, WherePredicate,
};
pub use literal::{parse_i64_literal, parse_i128_literal, parse_usize_literal};
pub use path::Path;
pub use pattern::{ClosureParam, Pattern, PatternField, PatternKind};
pub use stmt::{Block, Stmt, StmtKind};
pub use types::{TypeExpr, TypeExprKind};
