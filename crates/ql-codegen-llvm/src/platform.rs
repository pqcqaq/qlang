//! 目标平台描述：LLVM triple、datalayout 与 ABI 宽度都从这里取，而不是散落的常量。
//!
//! S5.0 只引入两个平台：宿主（沿用编译期探测的 triple）和裸机 `thumbv7m`。
//! 渲染器本身仍是平台无关的，平台差异只允许出现在这里，这样新增目标时不必
//! 再到 emitter/renderer 里逐处改宽度。

use crate::layout::LoadableAbiLayout;

/// 平台的内核形态：有宿主 OS，还是裸机（无 loader、由启动垫片接管入口）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformKernel {
    Hosted,
    BareMetal,
}

/// 一个可以生成 LLVM IR 的目标平台。
///
/// 字段全是 `&'static str`/标量，所以这个 spec 可以按值到处传（`Copy`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformSpec {
    /// 命令行与清单里使用的稳定名字（`host`、`thumbv7m`）。
    pub name: &'static str,
    /// 必须是 clang 归一化后的 triple 写法。
    ///
    /// clang 会把 `thumbv7m-none-eabi` 归一化成 `thumbv7m-none-unknown-eabi`；
    /// IR 里写非归一化名会让每个目标文件都触发 `-Woverride-module`。
    pub llvm_triple: &'static str,
    /// `target datalayout` 行的内容。
    ///
    /// 宿主取 `None`：宿主 IR 一直不写 datalayout（clang 按 triple 自行决定），
    /// 输出这一行会改变既有 golden 的字节，而 S5.0 的硬约束是宿主 IR 逐字节不变。
    /// 裸机必须写死实测值，否则 IR 在不同 LLVM 版本下可能被按宿主布局解读。
    pub data_layout: Option<&'static str>,
    /// 指针宽度（位）。用于按目标推导 `String` 等含指针的聚合布局。
    pub pointer_bits: u16,
    pub kernel: PlatformKernel,
}

/// bare 目标的归一化 triple（实测 clang 18 打印值，见 S5 design plan P-11）。
pub const THUMBV7M_LLVM_TRIPLE: &str = "thumbv7m-none-unknown-eabi";

/// thumbv7m 在 clang 18 下的实际 datalayout（P-11 直接抄录）。
///
/// `p:32:32` = 32 位指针、32 位对齐；`i64:64` = i64 8 字节对齐。
/// 后者是 `String` 仍是 `{ptr,i64}` 16/8 的原因：i64 没有降成 4 字节对齐。
pub const THUMBV7M_DATA_LAYOUT: &str = "e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64";

impl PlatformSpec {
    /// 宿主平台：triple 由编译期常量决定，与 S5 之前的输出完全一致。
    pub fn host() -> Self {
        Self {
            name: "host",
            llvm_triple: crate::naming::default_target_triple(),
            data_layout: None,
            pointer_bits: (usize::BITS) as u16,
            kernel: PlatformKernel::Hosted,
        }
    }

    /// 裸机 Cortex-M3 目标。
    pub fn thumbv7m() -> Self {
        Self {
            name: "thumbv7m",
            llvm_triple: THUMBV7M_LLVM_TRIPLE,
            data_layout: Some(THUMBV7M_DATA_LAYOUT),
            pointer_bits: 32,
            kernel: PlatformKernel::BareMetal,
        }
    }

    /// 按命令行/清单里的名字查平台；未知名字返回 `None` 让调用方报诊断。
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "host" => Some(Self::host()),
            "thumbv7m" | "thumbv7m-none-eabi" | THUMBV7M_LLVM_TRIPLE => Some(Self::thumbv7m()),
            _ => None,
        }
    }

    /// 已知平台名，用于 CLI 的诊断文案。
    pub fn known_names() -> &'static [&'static str] {
        &["host", "thumbv7m"]
    }

    pub fn is_bare_metal(&self) -> bool {
        self.kernel == PlatformKernel::BareMetal
    }

    pub fn pointer_bytes(&self) -> u64 {
        u64::from(self.pointer_bits) / 8
    }

    /// 运行时 ABI 里 `usize` 参数（spawn 的 env/out/stack 大小）的 LLVM 宽度。
    ///
    /// ABI v1.3 把这三个参数固定成 `u64`：32 位目标上由运行时把 `usize` 抬成
    /// `u64` 再传给调度器，codegen 因此不需要在任何目标上插入 trunc/zext。
    /// 这是 ABI 约定，不是寄存器宽度——`pointer_bits` 仍然是 32。
    pub fn abi_word_ty(&self) -> &'static str {
        "i64"
    }

    /// `memcmp` 长度参数的 LLVM 类型。
    ///
    /// 宿主 libc 的 `size_t` 是 64 位；裸机 v1 不链接 libc，长度参数由启动垫片
    /// 自带的 `memcmp(..., unsigned long long)` 接收，所以两边都必须是 i64。
    pub fn memcmp_length_ty(&self) -> &'static str {
        self.abi_word_ty()
    }

    /// `String` 值（`{ptr, i64}`）的可加载布局。
    ///
    /// 两种平台结果都是 16/8，但推导方式必须按指针宽度来：
    /// `size = align_to(ptr_bytes, 8) + 8, align = 8`。32 位下 ptr=4，经 8 字节
    /// 对齐补到 8，再加 i64 的 8 字节 = 16；宿主 ptr=8，直接 16。
    /// 之所以不是 12/4：datalayout 里 `i64:64` 让 i64 保持 8 字节对齐（AAPCS
    /// 也要求 8 字节对齐），`{ptr,i64}` 的整体对齐因此是 8。
    pub(crate) fn string_abi_layout(&self) -> LoadableAbiLayout {
        let ptr_bytes = self.pointer_bytes();
        LoadableAbiLayout {
            size: crate::abi::align_to(ptr_bytes, 8) + 8,
            align: 8,
        }
    }
}

impl Default for PlatformSpec {
    fn default() -> Self {
        Self::host()
    }
}
