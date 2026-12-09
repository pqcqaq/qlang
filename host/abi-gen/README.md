# abi-gen — Qlang host ABI 生成器

`host/abi/host-v1.abi` 是宿主 ABI 的**唯一真源**。本工具把这份声明生成为四份
产物，符号签名、错误码表在四份产物之间永远一致：

| 产物 | 路径 | 消费者 |
| --- | --- | --- |
| C11 头文件 | `host/ql_host.h` | `hostc` 的 C 实现、外部嵌入方 |
| Qlang 包源码 | `host/abi-gen/out/std.host/src/lib.ql` | M2 建 `stdlib2` 时的 `std.host` |
| ABI 速查表 | `docs/design/host-abi.md` | 人（审阅、排错） |
| 契约测试 | `host/abi-gen/out/contract_test.c` | CI / 宿主实现方（编译期签名 + 错误码映射） |

**生成产物不要手改**：改 `.abi`，重新生成。`--check` 会拒绝过期产物。

## 构建与运行

本 crate 是独立 workspace（自带空的 `[workspace]`，不是仓库根 workspace 的成员），
因此可以只构建它，不需要动仓库根的 workspace 配置：

```bash
cargo run --manifest-path host/abi-gen/Cargo.toml -- host/abi/host-v1.abi --out .
```

`--out` 是**仓库根**（产物路径相对它计算），上例从仓库根运行，产物落在仓库根下。
也可以给绝对路径：`--out F:/qlang-wt/abigen`。

CLI：

```
abi-gen <abi-file> --out <dir> [--check]
```

* 退出码 `0`：成功 / `--check` 全部最新；
* 退出码 `1`：`--check` 有过期或缺失（stderr 逐文件给出 `missing` / `stale ... first diff at line N` 并用
  `abi-gen: X of N generated files are stale or missing under <dir>` 汇总），或参数错误；
* 退出码 `2`：命令行用法错误。

`--help` 打印用法。未知选项、重复选项、多余位置参数都报错。

### CI 用法

```bash
cargo run --manifest-path host/abi-gen/Cargo.toml -- host/abi/host-v1.abi --out . --check
```

`--check` 在内存里重新生成再和磁盘比对，**只读**：不写任何文件。比较容忍行尾差异
（Windows 上 Git 可能检出 CRLF），只报告内容漂移。缺文件也算 stale。

### 测试（不污染仓库 target/）

```bash
cargo test --manifest-path host/abi-gen/Cargo.toml --target-dir ../abi-gen-target
```

`--target-dir` 指向仓库外，所以不需要在仓库里创建 `target/`。测试覆盖：

* 解析器单测：类型、符号、errno 表、文档错误码引用、各类畸形输入；
* 生成器单测 + `tests/golden.rs` 黄金文件（`tests/fixtures/minimal.abi` → 四份期望产物）；
* `tests/cli.rs`：`--check` 的 missing / fresh / drift / CRLF 行为、生成确定性、用法错误退出码；
* `tests/golden.rs` 里还有一条针对真实 ABI 的断言：`committed_artifacts_match_the_generator`
  —— 已提交的四份产物必须和当前生成器输出一致，等于在测试里跑了一遍 `--check`。

## `.abi` 语法（按实现）

面向行的文本，UTF-8；行尾 CRLF/LF 均可，文件首可带 UTF-8 BOM；`|` 是列分隔符。

```text
# 头部：空行和 '#' 注释行
[functions]
name | ret | params | platforms | owner | doc
...任意多行...
[errno]
NAME | value
...任意多行...
```

* `[functions]` 必须在 `[errno]` 之前，各出现一次；两节之外不允许有内容。
* 函数行固定 6 列，列内两端空白被去掉：
  * `name`：**裸标识符**（`[A-Za-z_][A-Za-z0-9_]*`）。写 `name()` 是错误——真实 ABI 里没有
    括号，这里也不接受；
  * `ret`：`i64` 或 `void`；
  * `params`：逗号分隔的 `name:type`，`type ∈ {i64, bytes, buf, ptr}`；空列为无参数；
  * `platforms`：逗号分隔，取值 `all, host, bare, posix, win32`；`all` 只能单独出现；
    生成顺序按固定顺序 `all, host, bare, posix, win32` 归一化，与书写顺序无关；
  * `owner`：非空，用于头文件 / 头文件分组注释（`/* --- owner --- */`）；
  * `doc`：最后一列，**可以再包含 `|`**（按前 5 个 `|` 切分）。
* errno 行固定 2 列：`NAME | value`。`NAME` 是 `[A-Za-z_][A-Za-z0-9_]*` 的裸标识符；
  `value` 是正整数且 `<= i32::MAX`。表按 value 严格递增（同值/倒序都报错）。
* 交叉校验：函数名、参数名、errno 名不得重复；`doc` 里 `-ENAME` 形式的引用必须是已声明的错误码。
* 错误信息带 1-based 行号：`<path>:<line>: <message>`；行级校验通过后才做交叉校验，避免级联误报。

## 生成规则（确定性）

* 顺序：函数按源里声明顺序（生成器不重排）；errno 按源里顺序（已强制升序）。
* 输出只有 LF、UTF-8，无时间戳、无绝对路径、无主机名；同一输入 + 同一版本生成器 = 逐字节相同。
* 四份产物按固定顺序写：头文件、Qlang 包、文档、契约测试。
* 头文件带 `QL_HOST_H` guard、`stdint.h`、`extern "C"` 包裹、`QLH_VERSION`、`QLH_ERRNO_COUNT`；
  `bytes` → `const uint8_t *name, int64_t name_len`，`buf` → `uint8_t *name, int64_t name_cap`，
  `ptr` → `int64_t name`（裸地址，仅调用期间有效），`i64` → `int64_t`。
* errno 枚举名加 `QLH_` 前缀（`QLH_ENOENT = 2`），注释里保留 POSIX 原名。
* Qlang 包：`package std.host`，`extern "c"` 块里每个符号一个 `fn`（返回 `Int`/`Void`，
  `bytes` → `*const U8 + Int len`，`buf` → `*mut U8 + Int cap`，`ptr` → `Int`），错误码生成
  `pub const NAME: Int = value`；注释是中文 doc 注释。
* 文档：稳定标题 `# Host ABI 速查表（host-v1）`，一张 `| 符号 | 签名 | 错误码 | 说明 |` 表；
  正文标了 DO NOT EDIT 与重新生成命令。
* 契约测试：`_Static_assert` 校验 `QLH_ERRNO_COUNT` 与错误码数值（Linux glibc 的 `errno` 值域
  与表一致时才编 `errno.h` 断言；其它平台只校验表内部一致性），每个符号声明一个带类型的函数
  指针（签名不一致编译期报错），并在运行时检查错误码表的名称/数值完整性与一致性。

## 修改 ABI 的流程

1. 改 `host/abi/host-v1.abi`（新增符号、改签名、加错误码）；
2. `cargo run --manifest-path host/abi-gen/Cargo.toml -- host/abi/host-v1.abi --out .`；
3. 实现/更新宿主 C 代码，直到 `host/abi-gen/out/contract_test.c` 能通过编译（签名一致）；
4. 跑 `cargo test --manifest-path host/abi-gen/Cargo.toml --target-dir ../abi-gen-target`；
5. 一起提交 `.abi` 和四份生成产物。

契约测试只做编译期 + 表一致性检查，不链接实现；需要更强校验时再链接：
`cc -std=c11 -I host host/abi-gen/out/contract_test.c`（不加 `-c` 并在有实现时链接）。

## M1 边界与后续接线

M1 只产出 Qlang 源码，**尚未接入构建**：`host/abi-gen/out/std.host/src/lib.ql` 是生成产物，
不被任何包的 `package.json` 引用，旧 `stdlib` 不受影响。M2 建 `stdlib2` 时把 `std.host`
包源指向这个目录（或把生成物拷进 `stdlib2/packages/std/host/src/lib.ql`），届时
`extern "c"` 从"允许出现在这一份生成文件里"变为"只允许出现在 `std.host` 里"，并由构建
校验"生成物 == 磁盘文件"（等价于 `--check`）。
