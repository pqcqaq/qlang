//! The public surface: `CodegenMode`, `CodegenInput`, and the `emit_module` entry point.

use crate::error::CodegenError;
use ql_hir::{self as hir};
use ql_mir::{self as mir};
use ql_resolve::ResolutionMap;
use ql_runtime::RuntimeHookSignature;
use ql_typeck::TypeckResult;

use crate::emitter::ModuleEmitter;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodegenMode {
    Program,
    Library,
}

pub struct CodegenInput<'a> {
    /// Identity of this module: the `; ModuleID` of the IR and the module part
    /// of every emitted symbol. It must differ between the translation units of
    /// one program, because each restarts its item indexes at zero.
    pub module_name: &'a str,
    /// File name of the source this module was built from, for `source_filename`.
    /// It stays the real file name even when `module_name` is a qualified
    /// identity that would not name a file.
    pub source_file: &'a str,
    pub mode: CodegenMode,
    pub inline_runtime_support: bool,
    pub hir: &'a hir::Module,
    pub mir: &'a mir::MirModule,
    pub resolution: &'a ResolutionMap,
    pub typeck: &'a TypeckResult,
    pub runtime_hooks: &'a [RuntimeHookSignature],
}

pub fn emit_module(input: CodegenInput<'_>) -> Result<String, CodegenError> {
    ModuleEmitter::new(input).emit()
}
