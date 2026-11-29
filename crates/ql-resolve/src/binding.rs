use crate::ids::ScopeId;
use ql_ast::{Path, UseDecl, UseItem};
use ql_span::Span;

use crate::resolution::{TypeResolution, ValueResolution};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedValueBinding {
    pub name: String,
    pub resolution: ValueResolution,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedTypeBinding {
    pub name: String,
    pub resolution: TypeResolution,
}

/// One source-backed import binding exposed through the resolver.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportBinding {
    pub path: Path,
    pub local_name: String,
    pub definition_span: Span,
}

impl ImportBinding {
    pub fn direct(use_decl: &UseDecl) -> Self {
        let local_name = use_decl
            .alias
            .clone()
            .unwrap_or_else(|| use_decl.prefix.segments.last().cloned().unwrap_or_default());
        let definition_span = use_decl
            .alias_span
            .unwrap_or_else(|| use_decl.prefix.last_segment_span().unwrap_or_default());

        Self {
            path: use_decl.prefix.clone(),
            local_name,
            definition_span,
        }
    }

    pub fn grouped(prefix: &Path, item: &UseItem) -> Self {
        let mut path = prefix.clone();
        path.segments.push(item.name.clone());
        path.segment_spans.push(item.name_span);

        Self {
            path,
            local_name: item.alias.clone().unwrap_or_else(|| item.name.clone()),
            definition_span: item.alias_span.unwrap_or(item.name_span),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParamBinding {
    pub scope: ScopeId,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GenericBinding {
    pub scope: ScopeId,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinType {
    Bool,
    Char,
    String,
    Bytes,
    Void,
    Never,
    Int,
    UInt,
    I8,
    I16,
    I32,
    I64,
    ISize,
    U8,
    U16,
    U32,
    U64,
    USize,
    F32,
    F64,
}
