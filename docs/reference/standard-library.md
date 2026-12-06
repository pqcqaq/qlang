# 标准库参考（指针页）

2026-12-06 复核：**这个路径在 `0d08fb8a` 上原本不存在**，审计清单（`target/stdlibaudit/plan.md` §6 第 1 行）把它列为“已存在”，实际没有；本页补上。本页是新增的索引，只负责指向权威文档，不复制它们的内容（避免第三次漂移）。

## 权威文档

| 内容 | 文档 |
| --- | --- |
| 逐包 API 签名、机制、设计取舍（规模最大的那份） | [docs/design/standard-library.md](../design/standard-library.md) |
| 错误怎么表达（`Result` / `Option` / `Int` 的裁决与码表） | [docs/design/stdlib-error-contract.md](../design/stdlib-error-contract.md) |
| 资源生命周期与“能力放类型还是命名空间” | [docs/design/stdlib-api.md](../design/stdlib-api.md) |
| 已支持/未支持面（含各包规模） | [docs/roadmap/current-supported-surface.md](../roadmap/current-supported-surface.md) |
| 包清单、`.qi` 与测试约定 | [stdlib/README.md](../../stdlib/README.md) |

## 当前规模（2026-12-06 实测，`7ccd12af`）

- 16 个包 + 1 个示例（`std.array`、`std.atomic`、`std.chan`、`std.core`、`std.hashmap`、`std.input`、`std.io`、`std.memory`、`std.option`、`std.out`、`std.result`、`std.strconv`、`std.string`、`std.task`、`std.test`、`std.thread`；示例 `examples/starter`）。
- `lib.ql` 合计 **4990** 行；**236 个 `pub fn` = 154 自由 + 82 方法**。
- 绿度：`ql test stdlib --link-input <libql_runtime.a>` **23 passed / 0 failed**、`ql check stdlib` 0、`ql check --sync-interfaces stdlib` 18 行 `ok:`、`ql project emit-interface --check stdlib` 17 个 `ok interface`。
- 错误枚举 4 个，均带 `code(&self) -> Int`（码表见错误契约文档）。

## 曾经漂移过的地方（避免再犯）

- 旧文本引用 `docs/reference/standard-library.md` 但文件不存在（本页补上指针）。
- 计数 178 = 140 + 38、179 = 139 + 40、169 = 122 + 47、159 = 152 + 7 都是历史快照，逐包相加今天复算不出；现役数字只认上面这组，由 `docs/design/standard-library.md` 的「2026-12-06 复测总表」统一记录。
- `target/docs-result/probes/out`、`target/docs-api-probe9` 这类探针路径是本地 scratch、不入库，文档里不再作为可复算证据引用。
