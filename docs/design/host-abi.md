# Host ABI 速查表（host-v1）

<!-- 本文件由 `host/abi-gen` 从 `host/abi/host-v1.abi` 生成，请勿手工编辑；
     修改 ABI 请改 `.abi` 单源后重新生成（同一命令加 `--check` 可在 CI 校验）。 -->

单源：`host/abi/host-v1.abi`（42 个符号 / 38 个错误码）。

约定：`i64` 返回值 `>= 0` 成功（0 / fd / 字节数），`< 0` 为 `-errno`；字符串/路径在边界上是 UTF-8 + `(ptr, len)`。`bytes` 展开为 `const uint8_t *name, int64_t name_len`，`buf` 展开为 `uint8_t *name, int64_t name_cap`，`ptr` 为 `int64_t` 地址。

错误码（POSIX 值域，共 38 个）：`EPERM` = 1、`ENOENT` = 2、`ESRCH` = 3、`EINTR` = 4、`EIO` = 5、`ENXIO` = 6、`E2BIG` = 7、`ENOEXEC` = 8、`EBADF` = 9、`ECHILD` = 10、`EAGAIN` = 11、`ENOMEM` = 12、`EACCES` = 13、`EFAULT` = 14、`EBUSY` = 16、`EEXIST` = 17、`EXDEV` = 18、`ENODEV` = 19、`ENOTDIR` = 20、`EISDIR` = 21、`EINVAL` = 22、`ENFILE` = 23、`EMFILE` = 24、`ENOTTY` = 25、`EFBIG` = 27、`ENOSPC` = 28、`ESPIPE` = 29、`EROFS` = 30、`EMLINK` = 31、`EPIPE` = 32、`EDOM` = 33、`ERANGE` = 34、`ENAMETOOLONG` = 36、`ENOSYS` = 38、`ENOTEMPTY` = 39、`ELOOP` = 40、`EOVERFLOW` = 75、`ETIMEDOUT` = 110。

## 符号

| 符号 | 签名 | 错误码 | 说明 |
| --- | --- | --- | --- |
| `qlh_alloc` | `int64_t qlh_alloc(int64_t size)` | — | 分配 size 字节，返回地址（0 = 失败） |
| `qlh_realloc` | `int64_t qlh_realloc(int64_t ptr, int64_t size)` | — | 重新分配；ptr=0 等价 qlh_alloc |
| `qlh_free` | `void qlh_free(int64_t ptr)` | — | 释放；ptr=0 安全 |
| `qlh_memcpy` | `int64_t qlh_memcpy(int64_t dst, int64_t src, int64_t size)` | — | 非重叠拷贝，返回 dst |
| `qlh_memmove` | `int64_t qlh_memmove(int64_t dst, int64_t src, int64_t size)` | — | 重叠安全拷贝，返回 dst |
| `qlh_memset` | `int64_t qlh_memset(int64_t dst, int64_t byte, int64_t size)` | — | 填充分节，返回 dst |
| `qlh_fd_open` | `int64_t qlh_fd_open(const uint8_t *path, int64_t path_len, int64_t flags)` | — | flags: 0=只读 1=写(截断) 2=读写 3=追加；返回 fd / -errno |
| `qlh_fd_read` | `int64_t qlh_fd_read(int64_t fd, uint8_t *out, int64_t out_cap)` | — | 读入 out_cap 字节，返回字节数（0 = EOF）/ -errno |
| `qlh_fd_write` | `int64_t qlh_fd_write(int64_t fd, const uint8_t *data, int64_t data_len)` | — | 写 data_len 字节，返回写入字节数 / -errno |
| `qlh_fd_close` | `int64_t qlh_fd_close(int64_t fd)` | — | — |
| `qlh_fd_seek` | `int64_t qlh_fd_seek(int64_t fd, int64_t offset, int64_t whence)` | — | whence: 0=SET 1=CUR 2=END |
| `qlh_fd_tell` | `int64_t qlh_fd_tell(int64_t fd)` | — | — |
| `qlh_fd_sync` | `int64_t qlh_fd_sync(int64_t fd)` | — | — |
| `qlh_fd_truncate` | `int64_t qlh_fd_truncate(int64_t fd, int64_t size)` | — | — |
| `qlh_stat_size` | `int64_t qlh_stat_size(const uint8_t *path, int64_t path_len)` | — | 普通文件字节数 / -errno |
| `qlh_stat_kind` | `int64_t qlh_stat_kind(const uint8_t *path, int64_t path_len)` | — | 0=文件 1=目录 2=其他 / -errno |
| `qlh_stat_mtime_ns` | `int64_t qlh_stat_mtime_ns(const uint8_t *path, int64_t path_len)` | — | 修改时间（Unix 纳秒）/ -errno |
| `qlh_dir_open` | `int64_t qlh_dir_open(const uint8_t *path, int64_t path_len)` | — | 返回目录迭代句柄 / -errno |
| `qlh_dir_next` | `int64_t qlh_dir_next(int64_t handle, uint8_t *out, int64_t out_cap)` | — | >0 名字字节数；0 = 结束；<0 -errno |
| `qlh_dir_close` | `int64_t qlh_dir_close(int64_t handle)` | — | — |
| `qlh_remove` | `int64_t qlh_remove(const uint8_t *path, int64_t path_len)` | — | 删除文件 |
| `qlh_rename` | `int64_t qlh_rename(const uint8_t *from, int64_t from_len, const uint8_t *to, int64_t to_len)` | — | — |
| `qlh_mkdir` | `int64_t qlh_mkdir(const uint8_t *path, int64_t path_len)` | — | — |
| `qlh_rmdir` | `int64_t qlh_rmdir(const uint8_t *path, int64_t path_len)` | — | — |
| `qlh_getcwd` | `int64_t qlh_getcwd(uint8_t *out, int64_t out_cap)` | — | 返回写入字节数（不含 NUL）/ -errno |
| `qlh_chdir` | `int64_t qlh_chdir(const uint8_t *path, int64_t path_len)` | — | — |
| `qlh_spawn` | `int64_t qlh_spawn(int64_t argv, int64_t argc)` | — | argv 为 UTF-8 char* 数组（地址），返回 pid / -errno |
| `qlh_wait` | `int64_t qlh_wait(int64_t pid)` | — | 返回退出码（0–255）/ -errno |
| `qlh_exit` | `void qlh_exit(int64_t code)` | — | — |
| `qlh_argv` | `int64_t qlh_argv(int64_t index, uint8_t *out, int64_t out_cap)` | `-ENOENT` | 返回本进程 argv[index] 字节数 / -ENOENT |
| `qlh_env_get` | `int64_t qlh_env_get(const uint8_t *name, int64_t name_len, uint8_t *out, int64_t out_cap)` | `-ENOENT` | >0 值字节数；-ENOENT 缺失 |
| `qlh_env_set` | `int64_t qlh_env_set(const uint8_t *name, int64_t name_len, const uint8_t *value, int64_t value_len)` | — | — |
| `qlh_clock_ns` | `int64_t qlh_clock_ns(int64_t kind)` | — | 0=墙上（Unix 纳秒） 1=单调 |
| `qlh_sleep_ns` | `int64_t qlh_sleep_ns(int64_t ns)` | — | — |
| `qlh_random` | `int64_t qlh_random(uint8_t *out, int64_t out_cap)` | — | 填充 out_cap 字节（CSPRNG 优先） |
| `qlh_console_write` | `int64_t qlh_console_write(int64_t fd, const uint8_t *data, int64_t data_len)` | — | 写 fd（0/1/2），返回字节数 / -errno |
| `qlh_mmio_read8` | `int64_t qlh_mmio_read8(int64_t address)` | — | —（仅 bare） |
| `qlh_mmio_read16` | `int64_t qlh_mmio_read16(int64_t address)` | — | —（仅 bare） |
| `qlh_mmio_read32` | `int64_t qlh_mmio_read32(int64_t address)` | — | —（仅 bare） |
| `qlh_mmio_write8` | `void qlh_mmio_write8(int64_t address, int64_t value)` | — | —（仅 bare） |
| `qlh_mmio_write16` | `void qlh_mmio_write16(int64_t address, int64_t value)` | — | —（仅 bare） |
| `qlh_mmio_write32` | `void qlh_mmio_write32(int64_t address, int64_t value)` | — | —（仅 bare） |

## 平台标签

- `all`：所有平台都提供。
- `host`：带 OS 的宿主平台（不含裸机）。
- `bare`：裸机 / MMIO 目标。
- `posix`：POSIX 平台（Linux、macOS 等）。
- `win32`：Win32 平台。

Win32 的 `ERROR_*` 在 host 内映射到上表的 POSIX 值域，调用方永远只看到 POSIX 错误码。
