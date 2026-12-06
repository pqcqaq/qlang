#![cfg_attr(feature = "bare", no_std)]

//! S5 目标平台分层：同一套 ABI，两种执行环境。
//!
//! 能力集合在 [`RuntimeCapability`] 里声明为数据，后端与运行时库因此不会漂移。
//! 平台能力见 [`PlatformCapability`]：宿主进程内的 M:1 调度器（S0/S4.0）与
//! 裸机静态池调度器（S5.1/S5.2）共用 `qlrt_*` C-ABI 表面。
//!
//! The stackful fiber runtime (S0) lives in [`fiber`]: a single-threaded M:1 cooperative
//! scheduler behind the stable `qlrt_task_*` / `qlrt_scope_*` C ABI. See
//! `crates/ql-runtime/task.md` for the ABI contract.
//!
//! # Feature 矩阵
//!
//! | feature | 目标 | 执行环境 | 分配 |
//! | --- | --- | --- | --- |
//! | `hosted`（默认） | 宿主进程（Windows/Linux/macOS） | std 线程局部 + OS 保护页 | 堆 |
//! | `bare` | `thumbv7m-none-eabi`（Cortex-M3） | `PRIMASK` 临界区 + 静态池 | 零堆 |
//!
//! 两个 feature 互斥：符号集合相同，同时启用会让同名 `qlrt_*` 符号重复定义。
//! `bare` 下整个 crate 是 `#![no_std]`，`hosted` 下保持既有的 std 实现不变。
//!
//! 与执行环境无关的 ABI 家族（S5.3-MMIO 的 `qlrt_mmio_*`）不参与 feature 分支：
//! [`mmio`] 只依赖 `core::ptr` 的 volatile 访问，两个 feature 共用同一份实现。

#[cfg(all(feature = "hosted", feature = "bare"))]
compile_error!(
    "features `hosted` and `bare` are mutually exclusive: both define the qlrt_* ABI symbols"
);

#[cfg(not(any(feature = "hosted", feature = "bare")))]
compile_error!("enable exactly one platform feature: `hosted` (default) or `bare`");

mod capability;

/// 内存映射 I/O 的 `qlrt_mmio_*` C-ABI（S5.3-MMIO，ABI v1.5）：hosted/bare 共用。
mod mmio;

/// 平台无关的裸机执行环境地基（静态池、就绪队列、任务表、调度状态机）。
///
/// 只在 `bare` 下参与产品构建；宿主构建里也编译它，以便直接跑纯逻辑单测
/// （`cargo test -p ql-runtime` 不需要裸机目标即可验证状态机）。
#[cfg(any(feature = "bare", test))]
mod foundation;

pub mod fiber;

pub use capability::{PlatformCapability, RuntimeCapability, platform_capability};
