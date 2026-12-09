# Host ABI 速查表（host-v1）

<!-- 本文件由 `host/abi-gen` 从 `host/abi/minimal.abi` 生成，请勿手工编辑；
     修改 ABI 请改 `.abi` 单源后重新生成（同一命令加 `--check` 可在 CI 校验）。 -->

单源：`host/abi/minimal.abi`（6 个符号 / 2 个错误码）。

约定：`i64` 返回值 `>= 0` 成功（0 / fd / 字节数），`< 0` 为 `-errno`；字符串/路径在边界上是 UTF-8 + `(ptr, len)`。`bytes` 展开为 `const uint8_t *name, int64_t name_len`，`buf` 展开为 `uint8_t *name, int64_t name_cap`，`ptr` 为 `int64_t` 地址。

错误码（POSIX 值域，共 2 个）：`ENOENT` = 2、`EACCES` = 13。

## 符号

| 符号 | 签名 | 错误码 | 说明 |
| --- | --- | --- | --- |
| `fixture_alloc` | `int64_t fixture_alloc(int64_t size)` | — | 分配 size 字节（0 = 失败） |
| `fixture_free` | `void fixture_free(int64_t ptr)` | — | 释放；ptr=0 安全 |
| `fixture_write` | `int64_t fixture_write(int64_t fd, const uint8_t *data, int64_t data_len, uint8_t *out, int64_t out_cap)` | `-ENOENT` | 写 data_len 字节，读入 out_cap；-ENOENT |
| `fixture_open` | `int64_t fixture_open(const uint8_t *path, int64_t path_len, int64_t flags)` | `-EACCES` | 打开路径；-EACCES（仅 host, posix） |
| `fixture_bare` | `int64_t fixture_bare(int64_t address)` | — | 读 MMIO 字节（仅 bare） |
| `fixture_exec` | `int64_t fixture_exec(int64_t argv, int64_t argc)` | `-ENOENT` | 本进程 argv；-ENOENT（仅 host） |

## 平台标签

- `all`：所有平台都提供。
- `host`：带 OS 的宿主平台（不含裸机）。
- `bare`：裸机 / MMIO 目标。
- `posix`：POSIX 平台（Linux、macOS 等）。
- `win32`：Win32 平台。

Win32 的 `ERROR_*` 在 host 内映射到上表的 POSIX 值域，调用方永远只看到 POSIX 错误码。
