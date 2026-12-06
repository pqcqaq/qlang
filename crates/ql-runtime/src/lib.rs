//! The runtime contract the code generator emits calls against.
//!
//! Capabilities are declared here as data, so the backend and the runtime library
//! cannot drift apart. 旧 `async fn` 面向的 hook/executor 表面已随语言面移除。
//!
//! The stackful fiber runtime (S0) lives in [`fiber`]: a single-threaded M:1 cooperative
//! scheduler behind the stable `qlrt_task_*` / `qlrt_scope_*` C ABI. See
//! `crates/ql-runtime/task.md` for the ABI contract.

mod capability;
pub mod fiber;

pub use capability::RuntimeCapability;
