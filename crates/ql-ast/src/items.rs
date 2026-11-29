use ql_span::Span;

use crate::expr::Expr;
use crate::path::Path;
use crate::stmt::Block;
use crate::types::TypeExpr;

/// Parsed source file after syntactic analysis.
#[derive(Clone, Debug, PartialEq)]
pub struct Module {
    pub package: Option<PackageDecl>,
    pub uses: Vec<UseDecl>,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDecl {
    pub path: Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseDecl {
    pub prefix: Path,
    pub group: Option<Vec<UseItem>>,
    pub alias: Option<String>,
    pub alias_span: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseItem {
    pub name: String,
    pub name_span: Span,
    pub alias: Option<String>,
    pub alias_span: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Visibility {
    Private,
    Public,
}

/// Top-level declarations supported by the current front-end slice.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub span: Span,
    pub kind: ItemKind,
}

impl Item {
    pub const fn new(span: Span, kind: ItemKind) -> Self {
        Self { span, kind }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Function(FunctionDecl),
    Const(GlobalDecl),
    Static(GlobalDecl),
    Struct(StructDecl),
    Enum(EnumDecl),
    Trait(TraitDecl),
    Impl(ImplBlock),
    Extend(ExtendBlock),
    TypeAlias(TypeAliasDecl),
    ExternBlock(ExternBlock),
}

/// Reusable function signature model shared by free functions, trait items, and FFI declarations.
#[derive(Clone, Debug, PartialEq)]
pub struct FunctionDecl {
    pub span: Span,
    pub visibility: Visibility,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub abi: Option<String>,
    pub generics: Vec<GenericParam>,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub where_clause: Vec<WherePredicate>,
    pub body: Option<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Param {
    Regular {
        name: String,
        name_span: Span,
        ty: TypeExpr,
    },
    Receiver {
        kind: ReceiverKind,
        span: Span,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiverKind {
    ReadOnly,
    Mutable,
    Move,
}

/// Reusable generic parameter syntax from declaration sites.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericParam {
    pub name: String,
    pub name_span: Span,
    pub bounds: Vec<Path>,
}

/// A `where` clause predicate attached to a declaration signature.
#[derive(Clone, Debug, PartialEq)]
pub struct WherePredicate {
    pub target: TypeExpr,
    pub bounds: Vec<Path>,
}

/// Shared top-level representation for `const` and `static` declarations.
#[derive(Clone, Debug, PartialEq)]
pub struct GlobalDecl {
    pub visibility: Visibility,
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub value: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructDecl {
    pub visibility: Visibility,
    pub is_data: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<FieldDecl>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldDecl {
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumDecl {
    pub visibility: Visibility,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub variants: Vec<EnumVariant>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumVariant {
    pub name: String,
    pub name_span: Span,
    pub fields: VariantFields,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VariantFields {
    Unit,
    Tuple(Vec<TypeExpr>),
    Struct(Vec<FieldDecl>),
}

/// Trait declaration surface as parsed before semantic lowering.
#[derive(Clone, Debug, PartialEq)]
pub struct TraitDecl {
    pub visibility: Visibility,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub methods: Vec<FunctionDecl>,
}

/// Inherent or trait implementation block.
#[derive(Clone, Debug, PartialEq)]
pub struct ImplBlock {
    pub generics: Vec<GenericParam>,
    pub trait_ty: Option<TypeExpr>,
    pub target: TypeExpr,
    pub where_clause: Vec<WherePredicate>,
    pub methods: Vec<FunctionDecl>,
}

/// Extension method block for attaching methods outside the nominal type definition.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtendBlock {
    pub generics: Vec<GenericParam>,
    pub target: TypeExpr,
    pub where_clause: Vec<WherePredicate>,
    pub methods: Vec<FunctionDecl>,
}

/// Named alias or opaque alias declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeAliasDecl {
    pub visibility: Visibility,
    pub is_opaque: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub ty: TypeExpr,
}

/// Group of imported foreign function signatures under a shared ABI.
#[derive(Clone, Debug, PartialEq)]
pub struct ExternBlock {
    pub visibility: Visibility,
    pub abi: String,
    pub functions: Vec<FunctionDecl>,
}
