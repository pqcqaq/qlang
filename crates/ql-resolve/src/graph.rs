use crate::ids::ScopeId;

use crate::binding::{NamedTypeBinding, NamedValueBinding};

/// Lexical scopes produced while walking the HIR tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScopeGraph {
    scopes: Vec<Scope>,
}

impl ScopeGraph {
    pub fn len(&self) -> usize {
        self.scopes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.scopes.is_empty()
    }

    pub fn scope(&self, scope_id: ScopeId) -> &Scope {
        &self.scopes[scope_id.index()]
    }

    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    pub(crate) fn push(&mut self, scope: Scope) -> ScopeId {
        let id = ScopeId::from_index(self.scopes.len());
        self.scopes.push(scope);
        id
    }

    pub(crate) fn scope_mut(&mut self, scope_id: ScopeId) -> &mut Scope {
        &mut self.scopes[scope_id.index()]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<ScopeId>,
    pub value_bindings: Vec<NamedValueBinding>,
    pub type_bindings: Vec<NamedTypeBinding>,
}

impl Scope {
    pub(crate) fn new(kind: ScopeKind, parent: Option<ScopeId>) -> Self {
        Self {
            kind,
            parent,
            value_bindings: Vec::new(),
            type_bindings: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Module,
    Item,
    Block,
    Closure,
    MatchArm,
    ForLoop,
}
