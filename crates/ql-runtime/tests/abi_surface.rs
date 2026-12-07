//! ABI 表面冻结测试（ABI v1.6）。
//!
//! S1 起 ABI 冻结、只能追加；v1.4/v1.5/v1.6 都是追加。本测试把「宿主构建下
//! 恰好导出哪些符号」钉在源码层：逐个符号名在声明它的源文件里必须恰好出现
//! 一次，且总数必须等于清单长度。任何人误删、改名、重复声明都会在这里失败；
//! 追加新符号必须同步更新本清单与 ABI 文档。
//!
//! 不链接静态库、不依赖 trampoline：只读源文本，所以不需要 release staticlib
//! 或外部工具链。

#![cfg(feature = "hosted")]

/// 宿主构建（`hosted` + `reactor`）的 58 个 C ABI 导出符号，ABI v1.6。
///
/// 顺序：按声明文件字母序、文件内声明顺序。v1.6 在 v1.5 的 56 个之后追加
/// 2 个文件 I/O 符号（`qlrt_io_worker_threshold`、`qlrt_io_worker_reads`）。
const EXPECTED_SYMBOLS: &[&str] = &[
    // fiber/atomic.rs（11）
    "qlrt_atomic_alloc",
    "qlrt_atomic_compare_exchange_i64",
    "qlrt_atomic_fence",
    "qlrt_atomic_fetch_add_i64",
    "qlrt_atomic_free",
    "qlrt_atomic_load_i64",
    "qlrt_atomic_load_ptr",
    "qlrt_atomic_load_u8",
    "qlrt_atomic_store_i64",
    "qlrt_atomic_store_ptr",
    "qlrt_atomic_store_u8",
    // fiber/chan.rs（9）
    "qlrt_chan_capacity",
    "qlrt_chan_close",
    "qlrt_chan_free",
    "qlrt_chan_len",
    "qlrt_chan_new",
    "qlrt_chan_recv",
    "qlrt_chan_send",
    "qlrt_chan_try_recv",
    "qlrt_chan_try_send",
    // fiber/abi.rs（12：10 个文件 I/O + v1.6 的 2 个 worker 路由符号）
    "qlrt_io_backend",
    "qlrt_io_cancel",
    "qlrt_io_close",
    "qlrt_io_flush",
    "qlrt_io_open",
    "qlrt_io_pending",
    "qlrt_io_read",
    "qlrt_io_seek",
    "qlrt_io_size",
    "qlrt_io_worker_reads",
    "qlrt_io_worker_threshold",
    "qlrt_io_write",
    // mmio.rs（6）
    "qlrt_mmio_read16",
    "qlrt_mmio_read32",
    "qlrt_mmio_read8",
    "qlrt_mmio_write16",
    "qlrt_mmio_write32",
    "qlrt_mmio_write8",
    // fiber/abi_macro.rs（15：12 个任务 + 3 个作用域）
    "qlrt_scope_enter",
    "qlrt_scope_exit",
    "qlrt_scope_spawn",
    "qlrt_task_cancel",
    "qlrt_task_cancelled",
    "qlrt_task_detach",
    "qlrt_task_free",
    "qlrt_task_join",
    "qlrt_task_park",
    "qlrt_task_result",
    "qlrt_task_self",
    "qlrt_task_spawn",
    "qlrt_task_try_join",
    "qlrt_task_wake",
    "qlrt_task_yield",
    // fiber/thread.rs（5）
    "qlrt_thread_sleep",
    "qlrt_thread_spawn_blocking",
    "qlrt_thread_spawn_blocking_borrowed",
    "qlrt_thread_wait",
    "qlrt_thread_workers",
];

/// 声明 `#[unsafe(no_mangle)]` 导出符号的宿主源文件（相对 `tests/`）。
const HOSTED_ABI_SOURCES: &[&str] = &[
    include_str!("../src/fiber/abi.rs"),
    include_str!("../src/fiber/abi_macro.rs"),
    include_str!("../src/fiber/atomic.rs"),
    include_str!("../src/fiber/chan.rs"),
    include_str!("../src/fiber/thread.rs"),
    include_str!("../src/mmio.rs"),
];

/// ABI v1.5 冻结的 56 个符号：v1.6 必须是它们的超集（只追加、不删改）。
const V1_5_SYMBOL_COUNT: usize = 56;

fn symbol_export_count(source: &str) -> usize {
    source.matches("#[unsafe(no_mangle)]").count()
}

#[test]
fn hosted_build_exports_exactly_the_frozen_symbol_set() {
    let exported: usize = HOSTED_ABI_SOURCES
        .iter()
        .map(|s| symbol_export_count(s))
        .sum();
    assert_eq!(
        exported,
        EXPECTED_SYMBOLS.len(),
        "宿主构建的 `#[unsafe(no_mangle)]` 声明数必须等于 ABI 清单长度"
    );
    assert_eq!(EXPECTED_SYMBOLS.len(), 58, "ABI v1.6 的导出符号总数是 58");

    for symbol in EXPECTED_SYMBOLS {
        let needle = format!("fn {symbol}(");
        let found: usize = HOSTED_ABI_SOURCES
            .iter()
            .map(|s| s.matches(&needle).count())
            .sum();
        assert_eq!(found, 1, "符号 `{symbol}` 必须在宿主构建里恰好声明一次");
    }
}

#[test]
fn io_family_is_twelve_symbols_after_v1_6() {
    let io_symbols: Vec<&str> = EXPECTED_SYMBOLS
        .iter()
        .copied()
        .filter(|s| s.starts_with("qlrt_io_"))
        .collect();
    assert_eq!(io_symbols.len(), 12, "文件 I/O 家族 v1.6 起是 12 个符号");
    // v1.4 的 10 个仍然在，只追加了 worker 路由/诊断两个。
    assert!(io_symbols.contains(&"qlrt_io_worker_threshold"));
    assert!(io_symbols.contains(&"qlrt_io_worker_reads"));
    assert!(!io_symbols.contains(&"qlrt_io_worker_read"));
}

#[test]
fn abi_is_append_only_since_v1_5() {
    assert_eq!(
        EXPECTED_SYMBOLS.len(),
        V1_5_SYMBOL_COUNT + 2,
        "v1.6 相对 v1.5 只追加了 2 个文件 I/O 符号"
    );
    // v1.5 的 56 个符号全部保留在 v1.6 清单里（按名称抽查关键家族）。
    for symbol in [
        "qlrt_io_read",
        "qlrt_io_write",
        "qlrt_io_backend",
        "qlrt_mmio_read32",
        "qlrt_thread_spawn_blocking_borrowed",
        "qlrt_chan_try_send",
        "qlrt_atomic_fence",
        "qlrt_scope_spawn",
        "qlrt_task_yield",
    ] {
        assert!(
            EXPECTED_SYMBOLS.contains(&symbol),
            "v1.5 符号 `{symbol}` 不得从 ABI 消失"
        );
    }
}
