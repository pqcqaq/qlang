//! 旧 `async fn` 运行时 hook 的**遗留类型词汇**。
//!
//! 语言面（S1.5/W2）已经删除了 `async fn` / `await` / `spawn` / `for await`：
//! parser 直接报错，HIR 的 `Function::is_async` 恒为 false，因此这些 lowering
//! 分支不可达。旧 hook 的符号声明/定义（`qlrt_async_*`、`qlrt_executor_spawn`
//! 等）以及 ql-runtime 里的 `InlineExecutor` 时代表面已经删除。
//!
//! 这里只保留填充签名链所需的类型形状，让不可达分支仍能编译；任何路径都不会
//! 再为它们生成 IR，符号名也只是占位（永不发射）。
#![allow(dead_code)]


/// 已退休的旧 async hook 种类。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum RuntimeHook {
    AsyncFrameAlloc,
    AsyncTaskCreate,
    ExecutorSpawn,
    TaskAwait,
    TaskResultRelease,
    AsyncIterNext,
}

impl RuntimeHook {
    pub(crate) const fn stable_name(self) -> &'static str {
        match self {
            Self::AsyncFrameAlloc => "async-frame-alloc",
            Self::AsyncTaskCreate => "async-task-create",
            Self::ExecutorSpawn => "executor-spawn",
            Self::TaskAwait => "task-await",
            Self::TaskResultRelease => "task-result-release",
            Self::AsyncIterNext => "async-iter-next",
        }
    }

    /// 退休 hook 没有真实符号：链接期不会出现这些名字。
    pub(crate) const fn symbol_name(self) -> &'static str {
        match self {
            Self::AsyncFrameAlloc
            | Self::AsyncTaskCreate
            | Self::ExecutorSpawn
            | Self::TaskAwait
            | Self::TaskResultRelease
            | Self::AsyncIterNext => "qlrt_retired_async_hook",
        }
    }
}

/// 与旧 hook 表一致的 ABI 类型词汇。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub(crate) enum RuntimeAbiType {
    Void,
    Bool,
    I64,
    Ptr,
}

impl RuntimeAbiType {
    pub(crate) const fn llvm_ir(self) -> &'static str {
        match self {
            Self::Void => "void",
            Self::Bool => "i1",
            Self::I64 => "i64",
            Self::Ptr => "ptr",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) struct RuntimeHookParam {
    pub(crate) name: &'static str,
    pub(crate) ty: RuntimeAbiType,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RuntimeHookSignature {
    pub(crate) hook: RuntimeHook,
    pub(crate) return_type: RuntimeAbiType,
    pub(crate) params: &'static [RuntimeHookParam],
}

impl RuntimeHookSignature {
    pub(crate) fn render_contract(self) -> String {
        let params = self
            .params
            .iter()
            .map(|param| format!("{}: {}", param.name, param.ty.llvm_ir()))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "ccc {}({params}) -> {}",
            self.hook.symbol_name(),
            self.return_type.llvm_ir()
        )
    }
}