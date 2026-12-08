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

## 当前规模（2026-12-07 实测）

- 21 个包 + 1 个示例（`std.array`、`std.atomic`、`std.chan`、`std.core`、`std.env`、`std.fs`、`std.hashmap`、`std.input`、`std.io`、`std.memory`、`std.mmio`、`std.option`、`std.out`、`std.result`、`std.strconv`、`std.string`、`std.sync`、`std.task`、`std.test`、`std.thread`、`std.time`；示例 `examples/starter`）。逐包 API 与计数以 [stdlib/README.md](../../stdlib/README.md) 为准，本页不重复维护第二份数字。
- `packages/*/src/lib.ql` 合计 **9067** 行；**373 个 `pub fn` = 209 自由 + 164 方法**（2026-12-07 22:17 复测：在 8958 / 371 之上并入 `std.memory.Box[T]` 所有权契约切片 `memory` 254→363 行、17→19 个 `pub fn`）（2026-12-07 复测：task-217 增 `std.strconv` `format_u64`/`format_u64_radix` 与 `std.string` `pad_left`/`pad_right` 后为 6765 行 / 319 = 187 + 132；并入 `std.hashmap` 的 `MapStrInt`（625 → 1177 行、方法 +7）为 7310 行 / 326 = 187 + 139；并入 `std.string` 词法面（+16 `pub fn`、1093 → 1349 行）为 7566 行 / 342 = 195 + 147；并入 `std.env`（351 行 / 6 个 `pub fn` = 4 自由 + 2 方法）为 7917 行 / 348 = 199 + 149；本切片 `std.fs` 再加 **359 行 / 5 个自由函数**（`std.fs` 377 → 736 行、12 → 17 自由、方法数不变，新增 `join` / `basename` / `dirname` / `extension` / `is_absolute`），即 **8276 行 / 353 = 204 + 149**；并入泛型 `HashMap[K, V]` 后为 8948 行 / 371 = 207 + 164；2026-12-07 本切片 `std.array` 把 `Vec.push` 扩容改成「元素 move 进新块之后释放旧块」（`lib.ql` 345 → 355 行、`pub fn` 仍 12 + 10），复测为 **8958 行 / 371 = 207 + 164**）。
- 并入 `std.hashmap` 的泛型 `HashMap[K, V]`（+3 个具体分配入口 / +15 个方法、1177 → 1849 行）后为 **8948 行 / 371 个 `pub fn` = 207 自由 + 164 方法**；hashmap smoke 693 行。
- 2026-12-07 `std.memory.Box[T]` 所有权契约切片（p03 / p04 修复）：`box_get` 改为只借 `-> *T`、`box_set` 覆盖前先析构旧值、新增 `box_take` / `box_take_default` / `box_free`，`box_release` 保留为同义旧名、`box_pointer` 删除；memory 254→363 行、17→19 个 `pub fn`（0 方法）。全 workspace 静态复测（`Get-Content` / `Select-String` 口径）当前 21 包合计 **9067 行 / 373 个 `pub fn` = 209 自由 + 164 方法**。验证（`ql test stdlib` / `ql check .` / 项目例 176）由统一验证流水串行复跑。
- 2026-12-07 `std.hashmap` 第二次扩展（同一 Stage B 缺口）：新增**泛型** `HashMap[K, V]`——`HashMap.new(capacity, hash_key, keys_equal, release_key, release_value)` 与 `insert` / `get` / `contains` / `remove` / `len` / `capacity` / `is_empty` / `tombstones` / `is_valid` / `slot_tag` / `slot_key_pointer` / `slot_value_pointer` / `clear` / `free` 方法，外加 `hashmap_alloc` / `hashmap_grow` / `hashmap_release` 三个具体类型分配入口；`MapIntInt`、`MapStrInt` 与 15 个 `map_*` 自由函数零改动。K/V 要求可复制且无析构，哈希/比较/释放由调用方以函数值传入（无 trait bound 可用）。跨包消费实测：`ramdon_tests/executable_examples/170_hashmap_generic_symbol_table`（120 键符号表，`ql run` exit 42）；契约与边界见 [stdlib/README.md](../../stdlib/README.md) 的 `std.hashmap.HashMap[K, V]` 一节。
- 2026-12-07 `std.hashmap` 加法式扩展（Stage B 自举前端缺口）：新增 byte-keyed `MapStrInt`（`new` / `insert` / `get` / `remove` / `len` / `is_empty` / `free` 7 个方法；`insert` 把键字节拷进表自己的 arena，显式 `free` 释放），`MapIntInt` 与 15 个 `map_*` 自由函数零改动；所有权契约、别名规则与「为什么不借用 / 为什么不只存哈希」见 [stdlib/README.md](../../stdlib/README.md) 的 `std.hashmap.MapStrInt` 一节与 [stdlib-api.md](../design/stdlib-api.md) §3.6。
- 2026-12-07（strutil 切片）：`std.string` 落地**词法级最小面**——`find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim` / `trim_start` / `trim_end` 8 个自由函数（`(String, …)` 入参）+ `StringView` 上 8 个同名只读方法（+16）。全部是**字节偏移契约**（`std.string` 不下探 UTF-8）：未命中返回 `-1`，不包装成 `Option`；`slice(start, len)` 越界直接 trap，`start`/`len` 为负或越过视图末尾同理；`slice` / `trim*` 返回零拷贝 `StringView`，生命周期跟随源块、API 不负责释放（源块仍由调用方 `std.io.free_string` 归还）；每个返回视图的入口在 `stdlib/packages/string/src/lib.ql` 的文档注释里写明借用与释放责任。可执行例子 `ramdon_tests/executable_examples/168_string_lexer_scan`（项目态 `ql run`，成功路径 exit 42 sentinel、静默；不再返回 0，避免空 `main`/空操作假通过）用它做 lexer 式扫描（标识符 / 数字 / 标点 / `//` 注释），并覆盖空 needle、超长 needle、尾部空白与堆块别名视图。
- `std.io` 的 `File.read` / `File.write` 单次请求 ≥ `POOL_MIN_BYTES`（**64 KiB**）时把 CRT 调用借给 `std.task.spawn_blocking` 的 worker，owner fiber 让出；小 IO 保持同步、`close` / `Drop` 保持同步、池不可用回退同步。`File` 类型、record 布局、全部 `pub` 签名与 `AsyncFile` 均不变，契约与实测数据见 [concurrency.md §11.10](../design/concurrency.md)。
- `std.env` 的 `args(argc, argv)` 只是借用 CRT 的 `argv`（不复制、不拥有，生命周期 = 进程），`Args.at(i)` 才分配 UTF-8 堆块；`get` / `cwd` 每次调用都返回独立堆块，必须用 `std.env.free_string` 释放（重复释放/释放字面量返回 1 而不是破坏堆）。`cwd` 不做静态缓冲（语言没有模块级可变状态），因此每次调用都会分配；文档与测试见包内 `src/lib.ql` 与 `tests/smoke.ql`。
- 绿度：`ql test stdlib` **30 passed / 0 failed**（运行时静态库自动链接；`std.env` / `std.fs` 的 smoke 分别在 `packages/env/tests/smoke.ql` 与 `packages/fs/tests/smoke.ql` 中，测试文件数 20 → 21、用例数 29 → 30；`std.fs` 路径工具用例并入既有 fs smoke；`std.env` 由项目例 165 覆盖，`std.fs` 路径工具由项目例 167 覆盖）、`ql check stdlib` 0、`ql check --sync-interfaces stdlib` 23 行 `ok:`、`ql project emit-interface --check stdlib` 22 个 `ok interface`。
- 错误枚举 5 个（`IoError` / `ParseError` / `MapError` / `CapacityError` / `FsError`），均带 `code(&self) -> Int`（码表见错误契约文档）。

## 数字格式化 / 补边 / join（2026-12-07，task-217 增量）

- `std.strconv.format_u64(value: U64) -> String`：把 `U64` 打成十进制；结果总是一个新块，调用方 `free_string` 释放。
- `std.strconv.format_u64_radix(value: U64, radix: Int) -> String`：同上，`2..=36` 按给定进制（`a`–`z` 小写），越界（`<2` 或 `>36`）按十进制；无符号，不带 `+`。
- `std.string.String.pad_left(width: Int, fill: Int) -> String`：按**字节**把字符串补到 `width`，左侧补 `fill` 字节（空格传 `32`）；`width <= 长度` 时原样复制、不截断；结果总是新块。
- `std.string.String.pad_right(width: Int, fill: Int) -> String`：同上，补在右侧。
- `std.string.join[N](values: [String; N], separator: String) -> String`：已有入口、契约不变——把 `N` 个 `String` 用 `separator` 连进**一个**新块，输入保持不变，调用方释放结果。

## `AsyncFile` 大缓冲读的注意点（2026-12-07 补充）

- `std.io.AsyncFile.read` 的**结果**是异步交付的（完成包 + fiber park/wake，ABI 不变），但**提交**发生在 fiber 线程上：大缓冲 `ReadFile` 在返回 `ERROR_IO_PENDING` 之前可能先同步拷贝，实测 512 MiB 单次读把该 fiber 拖住 154–167 ms（64 MiB 17–19 ms、4 KiB 1–2 ms）。P1 之前大读应走 `spawn_blocking`——完全让出的 worker 路径，512 MiB 时 ticker `max_gap` 仅 1 ms；这也是 S4.5 对旧 `File` 大 IO 的 B2 改造所用的同一条池化路径——或分块读。机制与完成包收取时机的权威说明见 [concurrency.md](../design/concurrency.md) 的 IO-02 与 §11.5。

## 曾经漂移过的地方（避免再犯）

- 旧文本引用 `docs/reference/standard-library.md` 但文件不存在（本页补上指针）。
- 计数 178 = 140 + 38、179 = 139 + 40、169 = 122 + 47、159 = 152 + 7 都是历史快照，逐包相加今天复算不出；现役数字只认上面这组，由 `docs/design/standard-library.md` 的「2026-12-06 复测总表」统一记录。
- `target/docs-result/probes/out`、`target/docs-api-probe9` 这类探针路径是本地 scratch、不入库，文档里不再作为可复算证据引用。
