//! 构建目标平台：把 codegen 的 [`PlatformSpec`] 与驱动层的目标专属行为（clang 参数、
//! 启动垫片、链接脚本、产物扩展名）放在一起。
//!
//! S5.0 只有两个目标：宿主（默认，行为与引入平台前逐字节一致）和 `thumbv7m` 裸机。
//! 平台差异集中在这里，构建管线只问平台要参数，不自己判断 triple 或内核形态。

use std::path::Path;

use ql_codegen_llvm::PlatformSpec;

/// 渲染成目标文件/可执行文件前需要写进临时目录的启动垫片源码。
pub struct BootSource {
    pub file_name: &'static str,
    pub contents: &'static str,
}

const BARE_BOOT_SOURCES: &[BootSource] = &[
    // 向量表必须落在 flash 起始地址 0x0（lm3s6965evb/mps2-an385 复位时读这里）。
    BootSource {
        file_name: "vectors.c",
        contents: include_str!("../../../platform/bare/vectors.c"),
    },
    // Reset_Handler 负责 .data 搬运、.bss 清零，再把 main() 的返回值交给 semihosting。
    BootSource {
        file_name: "reset.c",
        contents: include_str!("../../../platform/bare/reset.c"),
    },
    // freestanding 目标没有 libc，这些符号只能自己提供。
    BootSource {
        file_name: "builtins.c",
        contents: include_str!("../../../platform/bare/builtins.c"),
    },
    // semihosting 是 S5.0 唯一的输出/退出通道（QEMU -semihosting）。
    BootSource {
        file_name: "semihost.c",
        contents: include_str!("../../../platform/bare/semihost.c"),
    },
    // MMIO/临界区垫片：S5.3 的 demo 使用，当前只编译不引用，会被 --gc-sections 丢弃。
    BootSource {
        file_name: "mmio.c",
        contents: include_str!("../../../platform/bare/mmio.c"),
    },
    // S5.3b1：CMSDK Timer0 ISR 垫片（向量表槽 24 引用它）。ISR 里 wake parked
    // fiber 会走运行时的延迟抢占路径；即使程序不用定时器也随启动垫片一起编译，
    // 保证向量表槽 24 在链接期有定义。
    BootSource {
        file_name: "timer0.c",
        contents: include_str!("../../../platform/bare/timer0.c"),
    },
];

const BARE_LINKER_SCRIPT: &str = include_str!("../../../platform/bare/link.ld");

/// 目标平台选择。`Copy` 且默认宿主，调用方可以按值传递。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Platform {
    spec: PlatformSpec,
}

impl Default for Platform {
    fn default() -> Self {
        Self::host()
    }
}

impl Platform {
    pub fn host() -> Self {
        Self {
            spec: PlatformSpec::host(),
        }
    }

    pub fn thumbv7m() -> Self {
        Self {
            spec: PlatformSpec::thumbv7m(),
        }
    }

    /// 接受稳定名（`host`/`thumbv7m`）或裸机 triple；未知名字返回 `None` 交给调用方报诊断。
    pub fn from_name(name: &str) -> Option<Self> {
        PlatformSpec::from_name(name).map(|spec| Self { spec })
    }

    pub fn known_names() -> &'static [&'static str] {
        PlatformSpec::known_names()
    }

    pub fn spec(&self) -> PlatformSpec {
        self.spec
    }

    /// 稳定平台名，用于诊断与 JSON 报告。
    pub fn name(&self) -> &'static str {
        self.spec.name
    }

    pub fn triple(&self) -> &'static str {
        self.spec.llvm_triple
    }

    pub fn is_bare_metal(&self) -> bool {
        self.spec.is_bare_metal()
    }

    /// clang 的目标参数。宿主返回空（保持既有命令与测试断言不变），裸机返回交叉编译所需的完整前缀。
    pub fn clang_target_arguments(&self) -> Vec<String> {
        if !self.is_bare_metal() {
            return Vec::new();
        }
        [
            "-target",
            self.spec.llvm_triple,
            // clang 只认真实参数形式的 `-mcpu=cortex-m3`；分开写会被当成未知参数。
            "-mcpu=cortex-m3",
            "-mthumb",
            "-ffreestanding",
            "-fno-builtin",
            "-fno-exceptions",
            "-fno-unwind-tables",
            "-fno-asynchronous-unwind-tables",
            "-nostdlib",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    /// 可执行产物的扩展名覆盖：裸机是 `.elf`，宿主沿用平台默认。
    pub fn executable_extension(&self) -> Option<&'static str> {
        self.is_bare_metal().then_some("elf")
    }

    /// 裸机的启动垫片；宿主为空。
    pub fn boot_sources(&self) -> &'static [BootSource] {
        if self.is_bare_metal() {
            BARE_BOOT_SOURCES
        } else {
            &[]
        }
    }

    /// 裸机的默认链接脚本；宿主为空（由系统链接器决定布局）。
    pub fn default_linker_script(&self) -> Option<&'static str> {
        self.is_bare_metal().then_some(BARE_LINKER_SCRIPT)
    }

    /// 链接脚本落在输出目录里的临时文件名。
    pub fn linker_script_file_name(&self) -> &'static str {
        "link.ld"
    }

    /// 文档/测试用的 QEMU 命令行；`None` 表示该平台不在 QEMU 里跑。
    pub fn qemu_command(&self, executable: &Path) -> Option<Vec<String>> {
        if !self.is_bare_metal() {
            return None;
        }
        Some(vec![
            "qemu-system-arm".to_owned(),
            "-M".to_owned(),
            // lm3s6965evb 的 FLASH 起点是 0x0，配合链接脚本直接 -kernel 加载。
            "lm3s6965evb".to_owned(),
            "-cpu".to_owned(),
            "cortex-m3".to_owned(),
            "-nographic".to_owned(),
            "-semihosting".to_owned(),
            "-kernel".to_owned(),
            executable.display().to_string(),
        ])
    }
}

/// clang 的 `--ld-path` 只接受可执行文件路径，无法携带 `args_prefix`（例如
/// `rust-lld -flavor gnu` 这种包装）。遇到时明确报错而不是拼出错误的命令。
pub(crate) const LINKER_PREFIX_UNSUPPORTED: &str = "the bare-metal linker must be a plain lld executable; `--ld-path` cannot carry a wrapper's arguments";

/// 生成本次链接需要的启动垫片源码文件，返回源码路径。
pub(crate) fn write_boot_sources(
    platform: &Platform,
    scratch_dir: &std::path::Path,
) -> std::io::Result<Vec<std::path::PathBuf>> {
    let mut sources = Vec::new();
    for source in platform.boot_sources() {
        let source_path = scratch_dir.join(source.file_name);
        std::fs::write(&source_path, source.contents)?;
        sources.push(source_path);
    }
    Ok(sources)
}
