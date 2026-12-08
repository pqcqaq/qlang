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
        /// `x: &T` — a read-only borrow parameter. The borrow is not part of
        /// `ty`: there is no standalone `&T` type form yet, so the parameter
        /// parser strips the `&` here and HIR re-spells the parameter type as a
        /// `*const T` pointer (the ABI and lowering of a raw pointer).
        is_borrow: bool,
        /// Constant expression evaluated at each call site that omits the
        /// argument. `None` means the argument is required.
        default: Option<Box<Expr>>,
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
    /// `&mut self` written with the reference spelling; the same receiver as
    /// `Mutable` (`var self`).
    Exclusive,
    /// `&self`: a by-reference receiver that reads the caller's place and may
    /// not write it. Unlike `Mutable`, it needs no writable place at the call
    /// site, so a `let` binding, a parameter or a temporary value can call it.
    Shared,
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
    /// The declaration only describes a type another package declares, so it
    /// carries the layout and the field visibility but owns nothing:
    /// `extern struct Handle { raw: *mut U8 }`. The dependency bridge writes
    /// one of these into a consumer module instead of the dependency's own
    /// declaration, which is what lets the type checker tell a field the
    /// consumer may reach from one it may not.
    pub is_extern: bool,
    pub is_data: bool,
    pub name: String,
    pub name_span: Span,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<FieldDecl>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FieldDecl {
    /// Whether the field is part of the type's published interface, i.e. whether
    /// another package may read it or name it in a struct literal.
    ///
    /// The default is `true`: a field written with no marker is part of the
    /// interface, which is what every declaration in the tree already assumes
    /// and what the committed `.qi` files spell out implicitly. A field written
    /// `opaque field: Int` is not, so another package cannot read it or build
    /// a value of the type without a constructor. `pub field: Int` spells the
    /// default out.
    pub is_pub: bool,
    pub name: String,
    pub name_span: Span,
    pub ty: TypeExpr,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumDecl {
    pub visibility: Visibility,
    /// See [`StructDecl::is_extern`]: the declaration describes a type another
    /// package declares, so its non-`pub` struct-variant fields are not
    /// reachable from here.
    pub is_extern: bool,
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
