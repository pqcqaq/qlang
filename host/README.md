# host/ —— Qlang 主机层（L0）

- `abi/host-v1.abi`：**ABI 单源**。C 头、`std.host` 包、文档表、契约测试都从它生成，禁止手改生成物。
- `ql_host.c`（M1 实现）：**一个 C 文件**，只做 OS 原语；POSIX / Win32 / bare 差异在本文件 `#if` 内收口。
- `tests/c_host_contract.c`（M1）：每个符号 happy path + 错误路径。
- `abi-gen/`（M1）：`host-v1.abi` → `ql_host.h` + `stdlib2/packages/host/src/lib.ql` + `docs/design/host-abi.md` 的生成器（独立 Rust crate，自带 `[workspace]`）。

设计依据：`docs/plans/2026-12-09-stdlib-architecture-design.md` §3–§5。
约定：边界上字符串一律 UTF-8 + (ptr,len)；返回 `Int` 时 `<0` 为 `-errno`；host 不拥有 Qlang 对象。