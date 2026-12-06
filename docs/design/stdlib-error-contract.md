# 标准库错误契约：失败怎么表达

> 2026-12-06，基于 `0d08fb8a` 的干净工作树实测（构建 `F:\qlang\target\stable\cargo`）。同一批计数：`stdlib` 16 个包、`lib.ql` 合计 4990 行、236 个 `pub fn`（154 自由 + 82 方法）。本文只裁决“错误怎么表达”，不改调用点。

## 0. 今天的三套表达

| 形态 | `pub fn` 数 | 典型入口 | 调用点 |
| --- | --- | --- | --- |
| `Result[T, E]` | 22 | `open` / `read_file` / `write_file` / `parse_int` / `map_insert` / `validate` | — |
| `Option[T]` | 35 | `at` / `pop` / `get` / `find_byte` / `parse_int_or` | — |
| 裸 `Int` 状态码 | 17 | `File.close(move self) -> Int`、`File.seek`、`write`、`remove_*`、`assert_*`、`Line.flush` | — |

合计 **268 个调用点**（`stdlib/packages/*/tests/smoke.ql` 与 `stdlib/examples/starter/tests/smoke.ql`；数字取自 2026-12-06 的审计，本轮未按形态逐个复核拆分，只复核了总数与 22/35/17 的入口分布）。三个数字相加是 74 个公开入口——没有一个入口返回“无表达”的失败。

## 1. 规则（裁决）

1. **有具体原因、且调用方有理由分支的失败 → `Result[T, E]`**，`E` 必须是包内 `pub enum` 的错误类型（今天 4 个：`IoError`、`ParseError`、`MapError`、`CapacityError`），枚举变体是原因的分类，不携带自由文本。
2. **“没有就是没有”——缺失不是错误 → `Option[T]`**（`get` / `at` / `find` / `parse_int_or` 的 `or` 形态）。同一次调用里既有“缺失”又有“格式错误”时，用 `Result`，`Option` 只承载前者。
3. **`Int` 状态码只允许两种角色**：(a) `main` 的退出码协议；(b) 与外部系统（C ABI、进程退出码）直接对接的边界。其余一律不用 `Int`。
4. **不放宽已有签名，不新增第三种**。改签名就是调用点迁移（S4），本轮不做；本轮只做**加性**改动：给 4 个错误枚举加 `code(&self) -> Int`，让“状态码”这一角色有一个唯一、稳定的来源，而不是每个调用点自己 `match`。
5. **`code()` 的编码是契约**：`0` 表示成功（由调用点表示，`code()` 本身不返回 0）；每个变体一个稳定的正整数；发布后只增不改、不复用已删的值。原因类型要加变体时，新变体拿新值。

## 2. 4 个错误枚举的码表（2026-12-06 起）

| 包 | 枚举 | 变体 → 码 |
| --- | --- | --- |
| `std.io` | `IoError` | `Open` 1、`Read` 2、`Write` 3、`Seek` 4、`Close` 5、`Remove` 6、`Rename` 7、`CreateDir` 8、`RemoveDir` 9、`Alloc` 10、`Cancelled` 11（S4.3：`AsyncFile` 的在途操作被 `cancel` 取消） |
| `std.strconv` | `ParseError` | `Empty` 1、`Sign` 2、`Digit(byte)` 3、`Overflow` 4、`BadRadix` 5 |
| `std.hashmap` | `MapError` | `Grow` 1 |
| `std.string` | `CapacityError` | `TooSmall` 1 |

这些值原先散落在各 `tests/smoke.ql` 的 `reason_code` / `insert_code` 里（smoke 注释称其为“独立 oracle”），现在 `code()` 是唯一来源，smoke 里保留一份**字面值**断言（`code_status()`）钉住码表：`reason_code` 改为 `reason.code()`，同时用字面值检查 `IoError.Open.code() == 1` 等，避免“实现与测试同错”。

## 3. 实现与语言约束

- 4 个枚举定义在各自 `src/lib.ql`，`impl X { pub fn code(&self) -> Int }` 紧跟在枚举定义之后（`std.io:88-99` 之后、`std.strconv:36-42` 之后、`std.hashmap:16-18` 之后、`std.string:36-38` 之后）。
- **不能把变体构造表达式直接当接收者**：`IoError.Open.code()` 在 `ql test` 下报 `LLVM IR backend foundation does not support item values here`；必须先绑定（`let open = IoError.Open; open.code()`），smoke 里就是这样写的。这是 LLVM 后端的当前限制，不是契约的一部分。
- `code()` 是 `&self` 方法，不消耗枚举值；`ParseError.Digit(byte)` 的 payload 按字节值保留在变体里，`code()` 返回 `3`，payload 仍可 `match` 取出。

## 4. `.qi` 与验收

- 改了 `src/lib.ql` 之后，`ql check --sync-interfaces stdlib` **不会重写**已提交的 `.qi`（实测：源文件改动后它照旧报 stale，且只输出 `ok:` 行）。要写盘用 `ql project emit-interface stdlib/packages/<pkg>/qlang.toml`（或 `ql project emit-interface stdlib`），再用 `ql project emit-interface --check` 验证（2026-12-06：17 个 `ok interface`、0 error）。
- 验收基线：`ql test stdlib --link-input <libql_runtime.a>` **23 passed / 0 failed**、`ql check stdlib` 退出 0、`ql check --sync-interfaces stdlib` 18 行 `ok:`、`ql project targets stdlib` 17 个成员。
- 本轮 `code_status()` 让 4 个 smoke 各多走一次字面值断言；`ql test stdlib --link-input` 是 23 个用例（16 包 + starter 各一个用例文件）。

## 5. 明确不做（residual）

- **不迁移 268 个调用点**：把 `Int` 状态码入口改成 `Result`（或反过来）会跨包改签名，属 S4 的迁移面；本轮只加 `code()`，让既有 `Int` 角色有唯一来源。
- **不给 `std.test` 的断言改 `Result`/`Never`**：`Never` 虽已落地（`test.AssertError`），断言是“可求和的失败位”，`main` 靠求和退出码定位（见 [stdlib-api.md](stdlib-api.md) 文首的“理由订正”）；改形态会破坏测试协议，属 S4。
- **不引入错误文本**：变体不带 `String` payload，保持零分配与确定性退出码。

## 6. 2026-12-07 追加：`std.fs.FsError`

`std.fs` 是 CRT 直映射包（`_wfopen` / `fread` / `fwrite` / `fclose` / `_wremove` / `_wrename` / `_wmkdir` / `_wrmdir` / `GetFileAttributesW`），失败形态沿用本契约第 1、4 条，但错误类型**单独声明为 `std.fs.FsError`，不复用 `std.io.IoError`**：

| 包 | 枚举 | 变体 → 码 |
| --- | --- | --- |
| `std.fs` | `FsError` | `Open` 1、`Read` 2、`Write` 3、`Seek` 4、`Close` 5、`Remove` 6、`Rename` 7、`CreateDir` 8、`RemoveDir` 9、`Alloc` 10 |

理由：`std.fs` 只依赖 `std.result` / `std.string` / `std.memory`，不依赖 `std.io`；若要复用 `IoError`，`std.fs.qi` 里就得把 `std.io` 的类型搬进来，既多一个编译期依赖，也让两个包的错误码演化互相绑死。两张码表**刻意逐项同值**（1..10），所以调用方按 `code()` 分支时不必记两套数字；`std.fs/tests/smoke.ql` 的 `code_status()` 同样按字面值钉住码表（测试与实现不同错的独立 oracle）。新枚举的 `code()` 也遵守第 5 条：`0` 不出现、只增不改、不复用。

验收（2026-12-07 实测，19 包）：`ql test stdlib` **26 passed / 0 failed**、`ql check stdlib` 退出 0、`ql check --sync-interfaces stdlib` **21 行 `ok:`**、`ql project emit-interface --check stdlib` **20 个 `ok interface`**、版本控制里的 `.qi` **20 个**。本文第 0–5 节的 16 包 / 4990 行 / 236 个 `pub fn` 是 2026-12-06 的快照，不再重算。
