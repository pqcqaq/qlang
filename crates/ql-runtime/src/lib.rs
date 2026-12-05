//! The runtime contract the code generator emits calls against.
//!
//! Capabilities, hooks, and their ABI signatures are declared here as data, so the backend
//! and the runtime library cannot drift apart.
//!
//! The stackful fiber runtime (S0) lives in [`fiber`]: a single-threaded M:1 cooperative
//! scheduler behind the stable `qlrt_task_*` / `qlrt_scope_*` C ABI. See
//! `crates/ql-runtime/task.md` for the ABI contract.

mod capability;
mod executor;
pub mod fiber;
mod hook;
mod signature;

pub use capability::RuntimeCapability;
pub use executor::{Executor, InlineExecutor, JoinHandle, ReadyJoinHandle, Task};
pub use hook::{RuntimeAbiType, RuntimeHook, RuntimeHookParam, RuntimeHookSignature};
pub use signature::{
    collect_runtime_hook_signatures, collect_runtime_hooks, runtime_hook_signature,
    runtime_hooks_for_capability,
};
