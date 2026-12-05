//! `--link-input` 的进程内收集与读取。
//!
//! `ql` 每次进程只执行一条命令，因此这里用进程级存储保存本次命令行给出的
//! 额外链接输入（例如 ql-runtime 的 staticlib）。这样 `build` / `run` / `test`
//! 三条入口不必层层修改内部签名，最终由唯一的构建出口
//! `build_single_source_target_with_inputs_result` 统一合并给 ql-driver。

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

static LINK_INPUTS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();

fn slot() -> &'static Mutex<Vec<PathBuf>> {
    LINK_INPUTS.get_or_init(|| Mutex::new(Vec::new()))
}

/// 记录本进程收集到的 `--link-input` 输入；重复调用时以最后一次为准。
pub(crate) fn set_link_inputs(link_inputs: Vec<PathBuf>) {
    if let Ok(mut slot) = slot().lock() {
        *slot = link_inputs;
    }
}

/// 读取 `--link-input` 收集到的额外链接输入；未传该选项时返回空列表。
pub(crate) fn link_inputs() -> Vec<PathBuf> {
    slot()
        .lock()
        .map(|slot| slot.clone())
        .unwrap_or_default()
}

/// 解析一个 `--link-input <path>` 选项：`index` 指向选项名，成功时前移到路径。
pub(crate) fn parse_link_input_option(
    command: &str,
    remaining: &[String],
    index: &mut usize,
    link_inputs: &mut Vec<PathBuf>,
) -> Result<(), u8> {
    let Some(value) = remaining.get(*index + 1) else {
        eprintln!("error: `{command} --link-input` expects a file path");
        return Err(1);
    };
    link_inputs.push(PathBuf::from(value));
    *index += 1;
    Ok(())
}
