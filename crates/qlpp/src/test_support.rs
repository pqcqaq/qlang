//! 测试用临时目录工具（仅在 `cfg(test)` 下编译，不进入公开 API）。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 测试结束时自动删除的临时目录。
pub(crate) struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub(crate) fn new(tag: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "qlpp-{tag}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("创建测试临时目录失败");
        TempDir { path }
    }

    /// 在临时目录里写入一个相对路径文件，返回其绝对路径。
    pub(crate) fn file(&self, relative: &str, contents: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("创建测试子目录失败");
        }
        fs::write(&path, contents).expect("写入测试文件失败");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
