//! Driving a full build: code generation, the external toolchain, and artifact layout.
//!
//! [`build_file`] and friends take a source file through the backend and then through
//! clang/ar to produce the requested artifact.

mod atomic_write;
mod build;
mod ffi;
mod platform;
mod toolchain;

pub use platform::Platform;

pub(crate) use atomic_write::replace_file_atomically;
pub use atomic_write::write_file_atomically;
pub use build::{
    BuildArtifact, BuildCHeaderOptions, BuildEmit, BuildError, BuildOptions, BuildOutputLock,
    BuildProfile, RuntimeLinkInputResolver, RuntimeLinkStage, acquire_build_output_locks,
    build_file, build_file_with_link_inputs, build_source_with_link_inputs,
    build_source_with_link_inputs_and_runtime, default_output_path,
};
pub use ql_analysis::FrontendKind as BuildFrontend;
pub use ql_analysis::FrontendOptions as BuildFrontendOptions;
pub use ffi::{
    CHeaderArtifact, CHeaderError, CHeaderOptions, CHeaderSurface, default_c_header_output_path,
    default_c_header_output_path_for_surface, emit_c_header, resolve_c_header_output_path,
};
pub use toolchain::{
    ArchiverFlavor, ArchiverInvocation, DiscoveredToolchain, ProgramInvocation, ToolchainError,
    ToolchainOptions, discover_toolchain,
};
