# Qlang Stdlib

> 同步记录：2026-12-07（S5.3a-MMIO：新增 `std.mmio` 包与 ABI v1.5 的 6 个 `qlrt_mmio_*` 符号（`read8/16/32` + `write8/16/32`，地址 `Int`/i64、volatile 恰好一次访问）；`ql test stdlib` 28→29 passed、包数 19→20、全 workspace 计数复测为 **319 个 `pub fn` = 187 个自由函数 + 132 个方法**（task-217 的 std-fmt 增量：`std.strconv` 补 `format_u64` / `format_u64_radix` 2 个自由函数、`std.string` 补 `pad_left` / `pad_right` 2 个方法）、`.qi` 20→21 个、`check --sync-interfaces` 22 行 `ok:`、`project emit-interface --check` 21 个 `ok interface`。同日 S4.3：`std.io` 加法式新增 `AsyncFile` 与 ABI v1.4 的 10 个 `qlrt_io_*` 符号，Windows IOCP、其它平台同步退化；同日早些时候 `std.fs` / `std.time` 两个纯 `extern "c"` CRT 直映射包让包数 17→19、`.qi` 18→20 个、`emit-interface --check` 18→20 个 `ok interface`）。

> 后续：2026-12-07 `std.hashmap` 扩展（Stage B 自举前端缺口）：新增 byte-keyed `MapStrInt`（`new` / `insert` / `get` / `remove` / `len` / `is_empty` / `free` 共 7 个方法，`MapStrState` 只作内部布局），hashmap 行 17→24（**15 个自由函数 + 9 个方法**）、包内 `lib.ql` 625→1177 行；并入 task-217 的格式化增量后全 workspace 复测 **326 个 `pub fn` = 187 个自由函数 + 139 个方法**（`packages/*/src/lib.ql` 合计 7310 行）。包数仍是 20、`.qi` 仍 21 个、`check --sync-interfaces` 22 行 `ok:`、`emit-interface --check` 21 个 `ok interface`、`ql test stdlib` 29 passed（smoke 加在既有 hashmap 测试文件里，不新增测试条目）。

> 后续：2026-12-07 `std.string` 词法面（strutil 切片）：新增 `find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim` / `trim_start` / `trim_end` 8 个自由函数与 `StringView` 上 8 个同名只读方法；`std.hashmap` 的 `MapStrInt` 与 task-217 的格式化增量也已在同一轮合并。全 workspace 复测 **342 个 `pub fn` = 195 个自由函数 + 147 个方法**（`packages/*/src/lib.ql` 合计 7566 行，19 个 smoke 文件 4340 行）。`ql test stdlib` 29 passed。

> 2026-12-07 追加：`std.fs` 增 `join` / `basename` / `dirname` / `extension` / `is_absolute` 五个纯字符串路径工具（纯字节变换、不碰文件系统、无 ABI / 编译器改动；`std.fs` 377→736 行、自由函数 12→17、方法数不变；并入 main 的 `std.env`（351 行 / 6 个 `pub fn`）后全 workspace 为 **8276 行 / 353 个 `pub fn` = 204 个自由函数 + 149 个方法**，相对上面 `std.string` 词法面批次 +359 行 / +5 自由函数）；测试与绿度：`ql test stdlib` 30 passed（`std.env` 的 smoke 为第 21 个测试文件，路径用例并入既有 `std.fs/tests/smoke.ql`，`std.env` 由项目例 165、路径工具由项目例 167 覆盖）。

> 2026-12-07 追加（两笔合并）：`std.array` 的 `Vec.push` 扩容修复——旧实现把元素 move 进更大的新块后只改 `store`/`slots`、从不释放旧块，每跨一次容量翻倍就泄漏一个 buffer（dropprobe a16 实测扩容后旧块 `block_is_owned` 仍为 1）；现在元素搬完之后 `vec_release(previous)` 释放旧块（元素所有权已转移，只释放内存、不再析构元素），`lib.ql` 345→355 行（`pub fn` 仍 12 + 10），项目例 `176_sync_vec_grow_frees_old_buffer` 覆盖 1000 次 push / 9 次扩容（exit 42）。
> 2026-12-07 `std.memory.Box[T]` 所有权契约修正（dropprobe 已确认的 p03 / p04 缺陷）：`box_get` 从值返回改为**只借** `-> *mut T`（不再把载荷复制出第二个所有者），`box_set` 覆盖前先析构旧值，新增 `box_take`（搬走所有权、恰好一次）/ `box_take_default`（换入新值并交回旧值）/ `box_free`（析构载荷一次 + `block_is_owned` 闸门），`box_release` 保留为同义旧名，删掉暴露裸指针的 `box_pointer`；`std.memory` 254→363 行、`pub fn` 17→19（0 方法）。两笔合并后全 workspace 复测（2026-12-07 22:17，`Get-Content` + `^pub fn` / `^\s+pub fn` 口径）：**21 个包合计 9067 行 / 373 个 `pub fn` = 209 个自由函数 + 164 个方法**。smoke 覆盖加在既有 `std.array/tests/smoke.ql` 与 `std.memory/tests/smoke.ql`（测试文件数仍 21）；项目例 `176_memory_box_ownership`（项目态，exit 42）；设计裁决见 `docs/design/stdlib-api.md` §3.2。本轮写入由仓库统一验证流水串行复跑。

> 2026-12-07 末次复测（patterns / S1 合并后，HEAD `f54e4edf`）：`stdlib/qlang.toml` 21 个包 + `stdlib/examples/starter`；`packages/*/src/lib.ql` 合计 **9067** 行、**373 个 `pub fn` = 209 自由 + 164 方法**、20 个 smoke 文件共 5004 行；`ql test stdlib` **30 passed / 0 failed**、`project emit-interface --check` **22 个 `ok interface`**、`check --sync-interfaces` **23 行 `ok:`**、`ql check stdlib` 退出 0；签入 `.qi` 共 **22 个**。

> 历史：2026-12-06（S4.0：新增 `std.chan` / `std.atomic` / `std.thread` 三个包与 ABI v1.3 运行时链接说明；同日错误契约 `code()`、文档纠偏与 S5.0 平台说明也已合入）

`stdlib` 是仓库内的普通 Qlang workspace。它不是内置 prelude，也不是 registry 包。

它由 `stdlib/qlang.toml` 描述，成员是 **21 个包和 1 个示例**（2026-12-07 追加 `std.mmio`、`std.fs`、`std.time` 与 `std.env`）（S4.0 于 2026-12-06 加入 `std.chan` / `std.atomic` / `std.thread` 三个包与 `std.sync`；`std.task` 于 S3 加入）。`ql` 通过本地路径依赖消费它。三个 S4.0 包调用 `ql-runtime` 的 ABI v1.3 符号，自 2026-12-06 起链接阶段自动定位/构建并链入 `libql_runtime.a`，`ql test stdlib` 不再需要 `--link-input`（该参数仍用于额外用户库；见“验证”）。S4.3 起 `std.io.AsyncFile` 调用 ABI v1.4 的 `qlrt_io_*`，同一套自动链接机制按需定位/构建并链入 `libql_runtime.a`。S5.3a 起 `std.mmio` 调用 ABI v1.5 的 6 个 `qlrt_mmio_*`（hosted 与 bare 共用同一实现），同样自动链接。

## 包

| 包 | 导出函数 | 内容 |
| --- | --- | --- |
| `std.core` | 16 | 标量算术与比较、Int 数组聚合（`sum` / `product` / `average` / `min_of` / `max_of` / `median`） |
| `std.option` | 10 | `Option[T]` 及取值、映射、链式、压平 |
| `std.result` | 12 | `Result[T, E]` 及取值、成功侧/失败侧映射、与 `Option` 互转 |
| `std.array` | 22 | 10 个数组结构 helper（`len` / `at` / `sort` …）+ `Vec[T]`：`vec_alloc` / `vec_release` 两个自由函数 + 10 个方法 |
| `std.test` | 6 | 泛型断言：`assert_eq` / `assert_ne` / `assert_some` / `assert_none` / `assert_ok` / `assert_err` |
| `std.string` | 60（**10 个自由函数 + 50 个方法，含 `StringView` 的 20 个只读方法、`pad_left` / `pad_right` 与 1 个 `CapacityError.code`**） | `String` / `StringView` 的查找、切分、大小写转换、拼接与替换；按字节补边（`pad_left` / `pad_right`）与 `join`；`view()` 给出零拷贝只读视图；2026-12-07 加**词法面**（`find` / `find_from` / `rfind` / `index_of_byte` / `slice` / `trim*`，字节偏移契约：未命中 `-1`、`slice` 越界 trap、返回视图随源块生命周期） |
| `std.io` | 31（**15 个自由函数 + 16 个方法，含 `File`/`AsyncFile` 方法与 `IoError.code`**） | 同步 `File`（`&self` 读写 + `read_file` / `write_file` 等文件级入口）与 S4.3 加法式 `AsyncFile`（IOCP 异步读/写、seek/size/flush/pending/cancel/close；旧 `File` 零改动） |
| `std.memory` | 19 | `Box` / `Block` 与 `*_bytes` 系列裸内存操作；`Box[T]` 显式所有权契约：`box_get` 只借（`-> *mut T`）、`box_set` 覆盖前先析构旧值、`box_take` / `box_take_default` / `box_free`（`box_release` 为同义旧名，`box_pointer` 已删） |
| `std.strconv` | 11（**10 个自由函数 + 1 个 `ParseError.code` 方法**） | `format_int` / `format_hex` / `format_u64` / `format_u64_radix` / `parse_int` 一族（含 `*_view` 的 `StringView` 入口）整数与字符串互转；`ParseError.code` |
| `std.hashmap` | 24（**15 个自由函数 + 9 个方法**） | `MapIntInt` 的 `map_*` 系列插入、查询、删除与按槽遍历；2026-12-07 加法式新增 byte-keyed `MapStrInt`（`new` / `insert` / `get` / `remove` / `len` / `is_empty` / `free`，开放寻址 + 键字节拷进表自己的 arena，`MapIntInt` 零改动）；泛型 `HashMap[K, V]` 仍未落地；`MapError.code` / `MapIntInt.free` / `MapStrInt.free` |
| `std.out` | 24（**14 个自由函数 + 10 个 `Line` 方法**） | 写 stdout：`write*`（含 `write_view` / `write_line_view`）/ `print_*` 一族与 `Line` 行构造器，全部回 `Option[Int]`（没有 stderr 入口） |
| `std.input` | 4 | 读 stdin：`read_line` / `read_all` / `read_byte` / `read_int`，全部回 `Option`；目录名是 `packages/in`（`in` 是词法关键字），包名是 `std.input` |
| `std.task` | 5 | S3/S4.2 任务辅助：`yield()` / `cancelled()` / `detach[T](t: Task[T])`，S4.2 追加 `spawn_blocking(function, env)` / `join_blocking(job)` |
| `std.chan` | 18（**9 个自由 helper + 9 个 `chan[T]` 方法**） | S4.0 有界泛型通道：`new` / `send` / `recv` / `try_send` / `try_recv` / `close` / `free` / `capacity` / `len`；容量 0 是会合通道 |
| `std.atomic` | 39（**17 个自由函数 + 22 个方法**） | S4.0 堆单元原子类型：`AtomicInt` / `AtomicBool` / `AtomicPtr[T]` 的 load/store/fetch_add/compare_exchange + `fence`；内存序用五个 `order_*()` 函数（0..4，默认 seq_cst） |
| `std.thread` | 2 | S4.0 受控阻塞 worker：`sleep(ms)`（根上下文 park 等完成包，不算死锁）与 `workers()` |
| `std.fs` | 18（**17 个自由函数 + 1 个 `FsError.code` 方法**） | 2026-12-07 新增，CRT 直映射：`read_file` / `write_file` / `append_file`、`exists` / `is_file` / `is_dir` / `size`、`remove_file` / `remove_dir` / `rename` / `create_dir`、`free_string`；另有纯字符串路径工具 `join` / `basename` / `dirname` / `extension` / `is_absolute`（识别 `\` 与 `/`，返回新堆块、调用方 `free_string`）；`FsError` 与 `IoError` 同码表（1..10） |
| `std.env` | 6（**4 个自由函数 + 2 个方法**） | 2026-12-07 新增：`args(argc, argv)` 借用 CRT 的 `argv`（不复制、不拥有，生命周期 = 进程），`Args.at(i)` 才分配 UTF-8 堆块；`get` / `cwd` 每次调用返回独立堆块（须 `free_string`），重复释放/释放字面量返回 1；`cwd` 不做静态缓冲（语言无模块级可变状态） |
| `std.time` | 3 | 2026-12-07 新增：`wall_seconds`（CRT `time`）、`monotonic_ms`（QPC，实测 10 MHz）、`sleep_ms`（`_sleep`，实测粒度约 15.6 ms） |
| `std.mmio` | 6 | 2026-12-07 新增，ABI v1.5：`read8` / `read16` / `read32`、`write8` / `write16` / `write32`，地址为 `Int`（i64）；每次调用恰好一次 volatile 访问，**运行时不校验地址**（B-01，越界/非 MMIO 地址是调用方的责任） |

导出函数每个包按 `pub fn` 计数（**2026-12-07 实测**，自由函数用 `^pub fn `、方法用 `^    pub fn `）：core 16、option 10、result 12、array **12 + 10**、test 6、string **10 + 50**、io **15 + 16**、memory 19、strconv **10 + 1**、hashmap **18 + 24**、out **14 + 10**、in 4、task 5、chan **9 + 9**、atomic **17 + 22**、thread 2、sync **0 + 19**、env **4 + 2**、fs **17 + 1**、time 3、mmio 6，**合计 373 个 `pub fn` = 209 个自由函数 + 164 个类型上的方法**。表里“导出函数”一列是 `pub fn` 总数（string 的 60 就是 10 + 50）。方法数里各含 1 个 `code`：五个错误枚举 `IoError` / `ParseError` / `MapError` / `CapacityError` / `FsError` 各加一个 `code(&self) -> Int`（见 `docs/design/stdlib-error-contract.md`）。

全 workspace 实测（**2026-12-07**，同样的两条 `Select-String` 口径）：21 个包合计 **9067 行 / 373 个 `pub fn` = 209 个自由函数 + 164 个类型上的方法**；其中 `std.array` 355 行 / 12 + 10（2026-12-07 本切片：`Vec.push` 扩容把元素 move 进新块后释放旧块，旧实现每次扩容泄漏一个 buffer；dropprobe a16 的旧块 `block_is_owned` 由 1 变 0）、`std.atomic` 294 行 / 17 + 22、`std.chan` 157 行 / 9 + 9、`std.core` 154 行 / 16、`std.env` 351 行 / 4 + 2、`std.fs` 736 行 / 17 + 1、`std.hashmap` 1849 行 / 18 + 24、`std.input` 359 行 / 4、`std.io` 1172 行 / 15 + 16、`std.memory` 363 行 / 19、`std.mmio` 58 行 / 6、`std.option` 83 行 / 10、`std.out` 764 行 / 14 + 10、`std.result` 103 行 / 12、`std.strconv` 306 行 / 10 + 1、`std.string` 1349 行 / 10 + 50、`std.sync` 389 行 / 0 + 19、`std.task` 59 行 / 5、`std.test` 53 行 / 6、`std.thread` 30 行 / 2、`std.time` 83 行 / 3。

## 示例

`examples/starter` 是 `ql project init --stdlib` 使用的真实 starter 模板。

根目录的 `examples/fs-time` 是 2026-12-07 新增的最小真实用例：在示例包目录下建 `target/fs-time/`，写文件、读回、追加、用 `monotonic_ms` 量 `sleep_ms`、再清理；`main` 不打印任何东西，成功退出码 **42**（`ql run examples/fs-time` 实测 `$LASTEXITCODE` = 42）。

它同时有 lib 和 bin 两个 target，`src/main.ql` 是 `fn main() -> Int`。

## 推荐 API

命名规则见 `docs/design/standard-library.md` §4：不带类型后缀、一物一名全库唯一、`_ok`/`_err` 表方向、`_or` 表带回退、`_of` 表集合求标量、构造走枚举变体。

### `std.core`

标量：

- `abs(Int) -> Int`、`sign(Int) -> Int`（-1 / 0 / 1）、`compare(Int, Int) -> Int`（三路）
- `min` / `max`（`(Int, Int)` 与 `[Int; N]` 两个重载各自分开：`min`/`max` 收两值，`min_of`/`max_of` 收数组）
- `clamp(value, low, high) -> Int`
- `diff(left, right) -> Int`（无符号差）、`distance(value, low, high) -> Int`（到区间距离）
- `div(value, divisor) -> Option[Int]`、`rem(value, divisor) -> Option[Int]`：除数为 0 时是「商不存在」，用 `match` 或 `unwrap_or` 取值（旧的 `(Int, Bool)` 会同时交出「没算过的 0」和「算失败」两种含义）

数组：

- `sum`、`product`、`average`（`N == 0` 回 0）、`min_of`、`max_of`、`median`（内部就地交换，不跨包调 `array`）

### `std.array`

结构 helper（`T` 与 `N` 都泛型）：

- 形状：`len`、`is_empty`
- 访问：`at(values, index) -> Option[T]`（越界回 `Option.None`）。首/末元素用 `unwrap_or(at(values, 0), d)` / `unwrap_or(at(values, len(values) - 1), d)`
- 查询：`contains`、`index_of(values, needle) -> Option[Int]`（无则 `Option.None`）、`count`
- 谓词：`any(values, (T) -> Bool)`、`all(values, (T) -> Bool)`
- 变换：`reverse`、`sort(values, (T, T) -> Bool)`（比较器收「是否应排在前面」）

`Vec[T]` 是堆上的可增长容器，比数组多出运行期长度：

- 分配：`vec_alloc` / `vec_release`（与 `realloc` / `free` 直接对应，**非泛型**；`vec_element_size` 已删除，元素大小由容器方法自己算）
- 容器（`Vec[T]` 的方法，2026-12-05 起）：`Vec.new(capacity)`、`&self` 的 `len`/`capacity`/`is_empty`/`get`、`var self` 的 `set`/`push`（容量从 4 起步翻倍）/`pop`/`clear`、`move self` 的 `free`

`var self` 的四个方法 `set` / `push` / `pop` / `clear` 就地改调用者**自己的绑定**——接收者按 place 传，所以不需要 `values = vec_push(values, x)` 这种交回，也因此只能对 `var` 绑定调用（对 `let` 绑定调 `push` 报 ``cannot call a `var self` method through immutable binding``）；`push` 容量从 4 起步翻倍，`set` 只回 `Bool`（`false` 表示下标越过当前长度）。定长数组的 `at` 仍回 `Option[T]`，读不到就是 `Option.None`，不再有 `-1` 或回退值；`Vec[T]` 上对应的是 `get(&self, index) -> *mut T`，越界回空指针而不是 `Option[T]`——元素带析构器时 `Option[T]` 会成为第二个所有者（读它、丢弃它都会多释放一次），所以 `get` 只借地址：读值写 `let slot = values.get(i); let empty: *mut T = none; if slot == empty { ... } else { let value: T = unsafe { *slot } }`，拿走所有权用 `pop`。`set` / `clear` / `free` 在替换、腾空与释放前逐个析构旧元素（M6c1 起），所以容量复用不会漏析构。`var` 参数目前不存在，所以改一个**参数**里的 `Vec` 仍只能由调用者自己持有绑定。

### `std.option`

`Option[T]` 的构造走枚举变体：`Option.Some(v)`、`Option.None`。

- 判断：`is_some`、`is_none`
- 取值：`unwrap_or(value, fallback)`、`unwrap(value)`（`None` 退出进程）、`expect(value, code)`（`None` 以给定码退出）
- 映射：`map(value, (T) -> T)`、`and_then(value, (T) -> Option[T])`、`filter(value, (T) -> Bool)`
- 组合：`or(value, fallback)`（首个 `Some`）、`flatten(Option[Option[T]])`

`map` / `and_then` 的变换是**同入同出** `(T) -> T`，不是 `(T) -> U`：跨包泛型桥接在调用点无法合成新的结果类型（`docs/design/standard-library.md` §6 第 6 条）。`Option[Int] -> Option[String]` 这类映射由调用方自己写 `match`。

### `std.result`

`Result[T, E]` 的构造走枚举变体：`Result.Ok(v)`、`Result.Err(e)`。

- 判断：`is_ok`、`is_err`
- 取值：`unwrap_ok_or(value, fallback)`、`unwrap_ok(value)`（`Err` 退出进程）、`expect_ok(value, code)`
- 映射：`map_ok(Result[T, Int], (T) -> T)`、`map_err(Result[T, E], (E) -> E)`、`and_then_ok(Result[T, Int], (T) -> Result[T, Int])`
- 组合与转换：`or_ok(value, fallback)`、`ok_or(Option[T], error)`、`to_option`、`error_to_option`

`map_ok` / `and_then_ok` 把**错误类型钉在 `Int`**：跨包同名导出必须全库唯一、泛型桥接又要求调用点标注（§6 第 5、6 条），钉住错误侧后这两个函数只需要标注成功侧。失败侧改类型用 `map_err`。

### `std.io` / `std.strconv` / `std.hashmap`

失败一律走 `Result[T, <Domain>Error]`，不用 `-1` 哨兵、不用 `(T, Bool)`、不用 `Int` 状态码；每个包只有**一个**自己的错误枚举（`IoError` / `ParseError` / `MapError` / `CapacityError` / `FsError`），错误里不塞 errno，需要区分就自己拿 `match` 分支，取退出码用枚举上的 `code` 方法。五个错误枚举（`IoError` / `ParseError` / `MapError` / `CapacityError` / `FsError`）的 `code` 取值表与“为什么是枚举而不是整数”的裁决见 `docs/design/stdlib-error-contract.md`（2026-12-06 落地前四个，2026-12-07 加 `FsError`；0 留给成功，数值一经发布只增不改）。

- `std.io`：`open(path, mode) -> Result[File, IoError]`；`File` 是唯一的所有者，`is_open` / `read` / `write` / `seek` / `size` 都是 `&self` 方法（`let` 绑定就能连续调用）、`close(move self) -> Result[Int, IoError]` 是唯一的消耗动作，自由函数 `close_file(file) -> Result[Int, IoError]` 保留（体内就是 `file.close()`），析构也会关同一个文件；`read_file -> Result[String, IoError]`（字节数就是 `String` 的长度，失败分支交回的是字面量 `""`，**不能**再交给 `free_string`）、`write_file -> Result[Int, IoError]`（写出的字节数）；`remove_file` / `rename_file` / `create_dir` / `remove_dir` 只在失败时有话说，成功臂是 `Result.Ok(())`，所以回 `Result[Void, IoError]`。`exists(path) -> Bool` 仍是「有没有」的查询，`is_open` 只作诊断。
- `std.strconv`：`format_int` / `format_hex` / `format_u64` / `format_u64_radix` 把整数打成十进制/给定进制的**新 `String`**（调用方 `free_string` 释放；有符号入口负责 `-` 与最小负数，无符号入口不带符号，进制只收 `2..=36`、越界按十进制）；`parse_int` / `parse_int_radix -> Result[Int, ParseError]`，`ParseError` 区分 `Empty` / `Sign` / `Digit(byte)` / `Overflow` / `BadRadix`。
- `std.string`：`join(values, separator)` 把若干 `String` 用分隔符连进一个**新块**（输入保持不变）；`String.pad_left(width, fill)` / `pad_right(width, fill)` 按**字节**补边（空格传 `32`，宽度不足时原样复制、不截断），结果都由调用方释放。
- `std.hashmap`：`map_insert -> Result[Bool, MapError]`（`Ok(true)` 是新键、`Ok(false)` 是覆盖、`Err(MapError.Grow)` 是长不了）、`map_get -> Option[Int]`、`map_remove -> Bool`、`map_slot_key` / `map_slot_value` 也回 `Option[Int]`。
- `std.hashmap.MapStrInt`（2026-12-07，byte-keyed 符号表）：`new(capacity)` 建表、`insert(key: String, value: Int) -> Result[Bool, MapError]`（`Ok(true)` 新键 / `Ok(false)` 覆盖 / `Err(MapError.Grow)` 分配失败）、`get -> Option[Int]`、`remove -> Bool`、`len` / `is_empty`、`free(move self) -> Int`。开放寻址 + 墓碑删除，键身份是**字节内容**（长度先比、再逐字节比，不用哈希代替比较）。**所有权契约**：`insert` 把 key 字节拷进表自己的 arena，调用方在 insert 返回后即可 `free_string` 自己的 `String` 或复用它的缓冲，表内键与调用方缓冲之间没有别名；反过来，拿已经 `free_string` 的 `String` 再 `get` 是悬垂读取，调用方必须重新给出一份同字节的 `String`。**谁 free**：表只由显式 `free(move self)` 释放（arena + 四张槽数组 + 状态块一次释放，返回 0）；`remove` 只打墓碑、不回收键字节；`free(move self)` 收走绑定，同一绑定二次释放是编译错误而不是双重 free。**为什么是拷贝**：当前没有生命周期/借用语法，让表存「调用方缓冲的引用」无法在调用方释放后保证 sound；**为什么不能只存哈希**：碰撞时仍要二次比较，字节必须留在表里。

### `std.hashmap.HashMap[K, V]`（泛型容器，2026-12-07）

`HashMap[K, V]` 是包里唯一的**泛型**容器：`HashMap.new(capacity, hash_key, keys_equal, release_key, release_value)` 建表，`insert(var self, key: K, value: V) -> Int`（0 新键 / 1 覆盖 / 2 长不大或参数非法）、`get(&self, key: K) -> *mut V`（`none` = 不在）、`contains(&self, key: K) -> Bool`、`remove(var self, key: K) -> Option[V]`、`len` / `capacity` / `is_empty` / `tombstones` / `is_valid`、按槽位遍历的 `slot_tag` / `slot_key_pointer` / `slot_value_pointer`、`clear(var self) -> Int`、`free(move self) -> Int`。开放寻址线性探测 + 墓碑；槽标签 `0` 空 / `1` 在用 / `2` 墓碑（`slot_tag` 的返回面）。哈希与比较**没有 trait bound 可用**，所以把两个纯函数 `hash_key: (K) -> Int`、`keys_equal: (K, K) -> Bool` 作为函数值存进表；`String` 键用同包的 `hash_string` / `string_equals`。**所有权契约**：K、V 必须是**可复制且无析构**的类型（有析构的值会失去复制语义，塞不进裸露槽）；`insert` 把 key/value **所有权**交给表，覆盖、`remove`、`clear`、`free` 时由 `release_key: (K) -> Int` / `release_value: (V) -> Int` 归还资源；`get`/`contains` 只**借用**键（调用方保留自己的键并在用完后自行释放/复用）；`remove` 先把存储键交给 `release_key`，再把值所有权交回调用方（`Option[V]`）；`free(move self)` 收走绑定，二次释放是编译错误。**为什么现在能有泛型容器**：2026-12-07 实测跨包泛型桥在「镜像全部 pub 方法 + 具体类型分配入口 + 体内全走 pub 表面」的形状下可用（`ramdon_tests/executable_examples/170_hashmap_generic_symbol_table`，120 键符号表，`ql run` exit 42；smoke 的 `generic_int_status` / `generic_string_status` / `generic_hostile_capacity_status` 也覆盖）。边界仍是硬性的：`impl` 块里的**私有**辅助方法跨包不可见（消费包会重跑一遍泛型体，未标注 `pub` 的成员解析不到），所以这个实现**没有私有方法**，辅助逻辑要么内联、要么做成 `pub`；分配/释放用 `hashmap_alloc` / `hashmap_grow` / `hashmap_release` 三个具体类型入口。`K`/`V` 的复制语义、hook 必须不释放实参、以及「值没有 Drop 所以必须显式 hook」是本设计的全部前提。

### `std.out` / `std.input`

两个控制台包，失败同样走 `Result`/`Option`，**不用 `-1` 哨兵**：`std.out` 的 **12 个**自由写入入口全部回 `Option[Int]`（`None` = 写被拒；写入口覆盖 `Int` / `Bool` / `String` / `*const U8`，没有 `print_u64`——64 位值先 `format` 成字符串或用 `Line.number`），`std.input` 的四个读取入口回 `Option`（`None` = 没有更多输入）。这两个包**没有错误枚举**——“写不出去”与“读不到”都不需要分类原因，所以也没有 `code()`。

- `std.out`：`write(text)` / `write_line(text)` / `write_bytes(buffer, count)` / `write_newline()` 写 stdout；`print_int` / `print_line_int` / `print_bool` / `print_line_bool` / `print_hex` / `print_line_hex` / `print_line` 是“按类型分名字”的打印族。**stdout 是唯一目标，包内没有 stderr 入口**（`write_error` / `write_error_line` / `write_error_bytes` 从未导出，需要 stderr 请直接用 `std.io` 打开文件路径或调用方自己声明）。**每个打印都带类型名，不是重载**：跨包桥按符号生成 forwarder，同名不同参的两个 `pub fn` 会在链接期撞成 `invalid redefinition of function`。
- `std.out.Line`：`line_new() -> Line`，然后 `text` / `number` / `hex` / `radix` / `boolean` / `byte` / `pad_to` 逐段追加（都是 `var self`，绑定必须 `var`），`len` 看已攒多少字节，`finish(move self) -> String` 交回缓冲（**由调用方 `std.io.free_string` 释放**，`String` 不实现 `Drop`），`write_out_line(move self) -> Option[Int]` 直接写一行。没有 `repeat_byte`：重复字节用 `text` 或循环 `byte`。
- `std.input`：`read_line() -> Option[String]`（一行，不含终止符）、`read_all() -> Option[String]`（剩下全部）、`read_byte() -> Option[Int]`、`read_int() -> Option[Int]`。`read_line`/`read_all` 返回的 `String` 由本包分配，**要 `free_string`**；`read_int` 的“不是整数”与“没有输入”都是 `None`。

两个包都可直接 `ql run` 验证：一个依赖 `std.out` 的程序打印 `hello` / `42` / `true` / `ff` / `count=7` 后 `exit 42`，退出码即 42（探针是本地 scratch 工程，不入库；2026-12-06 复核）。

### `std.chan` / `std.atomic` / `std.thread`（S4.0，2026-12-06）

三个包是 ABI v1.3 运行时原语的 Qlang 表面。它们**不是**语言内建类型，也没有泛型 `Drop`，
所以释放是显式的；可执行产物必须链入 `ql-runtime` 静态库——工具链会按需自动定位/构建，
也仍可用 `--link-input` 显式指定。

- `std.chan`：`chan[T]` 是有界 FIFO，`chan.new(capacity)` 建通道；`send(v) -> Bool`（false = 已关闭）、
  `recv() -> Option[T]`（`None` = 已关闭且空）、`try_send(v) -> Option[Bool]`（`None` = 当前不可发送）、
  `try_recv() -> Option[T]`（`None` = 当前无值）、`close()`（幂等）、`free(move self)`（内部先 close；
  必须先关再释放，否则运行时 trap）、`capacity()` / `len()`。容量 0 是会合通道：发送方阻塞到接收方接手。
  **`chan[T]` 不可复制**是文档约定（结构体本身可复制，复制句柄会 double free）。根上下文（`main`）与
  fiber 都可以合法阻塞收发；所有上下文都堵在同线程通道上时，运行时在 1 s 后带提示 abort。
- `std.atomic`：`AtomicInt.new(initial)` / `AtomicBool.new(initial)` / `AtomicPtr[T].new(initial)` 返回
  堆单元句柄；`load()` / `store(v)` / `fetch_add(d)` / `compare_exchange(expected, desired)`（返回旧值）
  各有默认 seq_cst 形式与 `*_with(order)` 形式；五个内存序函数 `order_relaxed()` / `order_acquire()` /
  `order_release()` / `order_acq_rel()` / `order_seq_cst()` 返回 0..4（不能用 `pub const`：跨包值
  lowering 尚不支持）；`free(move self)` 释放。原子单元可跨线程原子访问，但 `free` 必须由分配线程完成。
- `std.thread`：`sleep(millis: Int)` 把睡眠交给受控阻塞 worker，调用上下文 park 等完成包（规范 S-10，
  不算死锁；`main` 里也能调）；`workers()` 返回池大小（2–4）。S4.0 没有通用 `spawn_blocking` 的
  Qlang 表面（语言没有函数指针类型），通用 thunk 的 C ABI 已就绪，留给以后。

```ql
let channel: chan[Int] = chan.new(0)
let handle = go receive_one(channel)
channel.send(42)
let value = handle.join()
channel.close()
channel.free()
```

### `std.io.AsyncFile`（S4.3，2026-12-07）

加法式新类型：**旧 `File` 与 `read_file` / `write_file` 等 18 个既有导出完全不变**。
`AsyncFile` 把读/写投递到运行时完成端口（ABI v1.4 的 10 个 `qlrt_io_*`），调用上下文 park、
由调度器在“无就绪上下文”时收完成包后唤醒，所以 `go` 出来的多个文件读写可以真正重叠，
而不是一个线程被同步 `ReadFile` 堵住。

- 打开与整文件入口：`async_open(path, mode) -> Result[AsyncFile, IoError]`（`mode` 用 `OpenMode.Read/Write/Append`）、
  `async_write_file(path, contents) -> Result[Int, IoError]`（写入字节数）、`async_read_file(path) -> Result[String, IoError]`
  （读出的 `String` 要 `free_string`）、`async_backend() -> Int`（1 = IOCP 真异步、0 = 同步退化实现，仅诊断用）。
- 方法（`AsyncFile` 是 move-only 所有者，句柄按整值移动）：`is_open(&self)`、`read(&self, buffer, capacity) -> Result[Int, IoError]`、
  `write(&self, contents) -> Result[Int, IoError]`（短写报错）、`seek(&self, offset, from: SeekFrom) -> Result[Int, IoError]`
  （只改运行时位置，不发 `SetFilePointer`）、`size`（失败报 `Err(IoError.Seek)`）、`flush`（同步 `FlushFileBuffers`）、
  `pending`（在途操作数，诊断用；同步后端恒 0）、`cancel`（取消在途操作，受影响的 `read`/`write` 返回
  `IoError.Cancelled`，`code()` = 11）、`close(move self)`。
- 语义与边界：同一 `AsyncFile` 一次只允许一个在途操作（QL 侧 move-only 保证不会有两个上下文同时用）；
  `close` **不会**代为取消——仍有在途 I/O 时是可读 trap，必须先 `cancel` 并等挂起 fiber 返回；
  `AsyncFile` 有析构体，`close` 之后析构不再重复关闭。所有上下文都阻塞在文件 I/O 上时，
  `QL_RT_IO_TIMEOUT_MS`（默认 30000 ms）到期会报可读 trap，而不是静默挂起。文件句柄带 owner epoch，
  跨线程使用会 trap（与任务句柄同一套规则）。
- **平台**：只有 Windows + `feature = "reactor"`（默认）是真 IOCP；其它平台（含 Linux）编译**同签名同步实现**，
  `async_backend()` 返回 0，语义正确但没有并发收益，Linux 的 epoll/io_uring 后端留 Plan P4。
- 链接：`AsyncFile` 调 ABI v1.4 的 `qlrt_io_*`；与 S4.0 相同的自动链接机制会按需构建/链入 `libql_runtime.a`，
  `--link-input` 仍可显式指定。
- 证据（**2026-12-07 实测**）：`cargo test -p ql-runtime --test io_reactor` → **7 passed / 0 failed**（同步完成快路径
  round-trip、`ERROR_IO_PENDING` 完成包唤醒、两个 fiber 同时被完成包唤醒、取消以 `-2` 完成、全阻塞耐心窗口 trap、坏句柄/重复 close trap），
  `examples/io-async` 并发 writer + 2 reader 项目态 `ql run` 退出 42（回归 `crates/ql-cli/tests/project_run_s4_io.rs`），
  `std.io` smoke 新增两个 async case（`ql test stdlib` 28 passed / 0 failed）。

```ql
let handle = go async_read_file("data.txt")
let text: Result[String, IoError] = handle.join()
```

### `std.test`

6 个断言全部返回 `0` 通过、`1` 失败：`assert_eq`、`assert_ne`、`assert_some`、`assert_none`、`assert_ok`、`assert_err`。

它**不包装** `std.core` / `std.array` 的函数——对某个库函数结果的断言由调用方自己写 `assert_eq(max_of(values), 9)`。断言只回答「这个谓词成不成立」。

**`assert_eq` / `assert_ne` 目前只对 `Int` / `Float` / `Bool` / `String` 可靠。** 数组与枚举的 `==` 在 `ql check` 阶段通过、在 `ql build` 阶段被后端拒绝：

```
error: LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons
```

所以断言两个数组相等要拆成逐元素断言（`assert_eq(left[0], right[0])`）或 `assert_eq(len(a), len(b))` 加逐元素比较，直到结构相等性落地。

## 已删除的历史 API

迁移前的 `stdlib` 是「按类型后缀拆函数族」：当时的**五包**（core / array / option / result / test，今天已是 **21 个包**）共 171 个导出（`core` 55、`array` 17、`option` 6、`result` 10、`test` 83），名字全部带 `_int` / `_ints` / `_bool` / `_bools` / `_array`。现在净删 115 个（计入 `array` 后来新增的 `Vec` 方法后 184 → 69）。

- `std.core` 删 39 个：`*_bounds_*` 5 个、`lower_bound_int` / `upper_bound_int` / `range_span_int` / `abs_diff_int` 4 个（等价物是 `min` / `max` / `diff`）、`is_*` 16 个、`in_*` / `is_outside_*` 6 个、`is_ascending_ints` / `is_strictly_ascending_ints` / `is_descending_ints` / `is_strictly_descending_ints` 4 个、9 个布尔 wrapper（`not_bool` / `and_bool` / `or_bool` / `xor_bool` / `implies_bool` / `all_bools` / `any_bools` / `none_bools` / `bool_to_int`）。谓词现在由调用方一行写出（`value % 2 == 0`），数组布尔谓词用 `array.any` / `array.all` 加一个 `(Bool) -> Bool`。
- `std.array` 删 14 个结构 helper 与纯转发：`first_array` / `last_array`（并入 `first_or` / `last_or`）、`count_mismatches_array`、`repeat_array`（语言级 `[value; N]`）、`sum_int_array` / `product_int_array` / `average_int_array` / `max_int_array` / `min_int_array`（数值归 `core`）、`all_bool_array` / `any_bool_array` / `none_bool_array`（用 `any` / `all`）。`at_array_or` 由三参改名 `at` 并改为返回 `Option[T]`。
- `std.option` 删构造器 `some` / `none_option`（改走 `Option.Some` / `Option.None`），`or_option` 改名 `or`。
- `std.result` 删构造器 `ok` / `err`，`unwrap_result_or` 改名 `unwrap_ok_or`，`or_result` 改名 `or_ok`，`error_or` 删除（语义由 `error_to_option` 取代）。
- `std.test` 83 → 6：`expect_eq` / `expect_ne` 改名 `assert_eq` / `assert_ne`，`expect_option_some` / `expect_option_none` / `expect_result_ok` / `expect_result_err` 改名 `assert_some` / `assert_none` / `assert_ok` / `assert_err`，其余 77 个转发删除（`merge_statuses` 的等价物是 `std.core.sum`）。
- `_or` / 裸指针 / 语言已有能力 三类冗余入口再删 13 个（2026-12-01）：`std.string.equal`（`String` 的 `==` 已能生成代码）、`std.memory` 的 `at` / `get` / `set` / `fill` / `swap` / `zero_bytes` / `copy_bytes` / `move_bytes` / `realloc_typed`（裸指针手写 `memcpy` 的入口，`Box` / `Block` 与 `*_bytes` 已够）、`std.array` 的 `first_or` / `last_or` / `vec_at_or`（fallback 参形态把 `Option` 的两个分支合并成一个值）。计数：`string` 22→21、`memory` 29→20、`array` 25→22。
- 早前还删过固定 arity 的 helper：`first3_array` / `reverse3_array` / `repeat3_array`、`sum3_int` / `max4_int` / `median3_int` / `all5_bool` / `is_ascending4_int`、`std.test` 的 `expect_*3/4/5` 与 `merge_status3/4/5/6`。

## 类型推断边界

- 带载荷的 `Option.Some(...)`、`Result.Ok(...)`、`Result.Err(...)` 可从 payload 推断。
- 零载荷的 `Option.None` 需要显式上下文。
- 跨包调用泛型函数时调用点要带类型标注：`let mapped: Option[Int] = map(parsed, double)`。不标注直接 `map(parsed, double)` 报 `cannot synthesize direct dependency public function bridge for generic function`。
- 把跨包泛型调用的结果直接嵌进另一层调用（`unwrap_or(map(x, f), 0)`）在 `ql build` 阶段会被拒（`LLVM IR backend foundation does not support imported value lowering yet`），先落到带标注的 `let` 再传进去。

## 本地依赖

带点的包名需要 quoted TOML key：

```toml
[dependencies]
"std.core" = "../stdlib/packages/core"
"std.option" = "../stdlib/packages/option"
"std.result" = "../stdlib/packages/result"
"std.array" = "../stdlib/packages/array"
"std.test" = "../stdlib/packages/test"
"std.chan" = "../stdlib/packages/chan"
"std.atomic" = "../stdlib/packages/atomic"
"std.thread" = "../stdlib/packages/thread"
"std.mmio" = "../stdlib/packages/mmio"
```

S4.0 的三个包依赖 `ql-runtime` 的 ABI v1.3：`ql run/build/test` 在链接阶段会自动定位已有构建产物（或从 checkout 现场 `cargo build -p ql-runtime`）并链入 `libql_runtime.a`，所以默认无需 `--link-input`；该参数仍可用，用于显式指定静态库（`QLANG_RUNTIME_STATICLIB` 环境变量同样可用）。

源码按 package path 平铺导入。模块限定调用今天分两种写法（2026-12-02 实测，探针在 `target/docs-fix/probe/mq`）：`use std.core` 之后直接写 `core.max(2, 1)` **可用**（exit 41）；`use std.core as c` 之后写 `c.max(2, 1)` **也可用**（exit 41）；但把包路径整体写成调用前缀的 `std.core.max(2, 1)` 仍报 `LLVM IR backend foundation cannot lower unresolved names`。回归见 `crates/ql-cli/tests/project_run_dependency_module_qualified_calls.rs:85-95`。

```ql
use std.array.len as len
use std.option.Option as Option
use std.result.Result as Result
use std.test.assert_eq as assert_eq
```

## 创建项目

```powershell
.\target\debug\ql.exe project init <app-dir> --stdlib <repo>/stdlib
.\target\debug\ql.exe project init <workspace-dir> --workspace --name app --stdlib <repo>/stdlib
```

第一条生成 `qlang.toml`、`src/lib.ql`、`src/main.ql` 和 `tests/smoke.ql`。
第二条生成 `packages/app/` 结构。
生成的 starter 直接复制 `examples/starter`。

## 验证

日常签入用这几条（S4.0 起 `test` 的链接阶段会自动补 `ql-runtime` 静态库，无需 `--link-input`；工具链会优先复用已有构建产物，找不到时从 checkout 现场构建）：

```powershell
.\target\debug\ql.exe project targets stdlib
.\target\debug\ql.exe check --sync-interfaces stdlib
.\target\debug\ql.exe project emit-interface --check stdlib
# 运行时静态库无需手工构建/指定：链接期自动复用已有产物或现场构建
.\target\debug\ql.exe test stdlib
```

四条都应退出 0。**2026-12-07 实测**：`check --sync-interfaces` **23 行 `ok:`**（21 个包的 `src/lib.ql` + starter 的 `lib.ql` 与 `main.ql`）、0 error；`project emit-interface --check` **22 个 `ok interface`**；不带 `--link-input` 的 `test stdlib` 是 **30 passed、0 failed**（21 个包各自的 smoke 加 starter 的 1 个用例；S4.3 的 28 → S5.3a 的 29 → 计入 `std.env` 后 30；运行时静态库自动链接）。`ql check stdlib` 退出 0。
单独跑一个包要带 `--package`，否则会把整个 workspace 的 smoke 一起跑：

```powershell
.\target\debug\ql.exe test stdlib/packages/core --package std.core
```

不带 `--package` 的 `ql test stdlib/packages/core` 只跑该包目录下的 smoke（**2026-12-06 实测**：`1 passed; 0 failed`）；要跑整个 workspace 用 `ql test stdlib`（30 passed；运行时静态库自动链接）。写作时记的 `1 passed; 10 failed` 是“其余包依赖 `core` 的 `.qi` 而这条路径不带 workspace 解析”那个状态，今天已不复现。

`unwrap` / `expect` / `unwrap_ok` / `expect_ok` 在失败分支调 `extern "c" fn exit`。`std.option` 把它声明为 `pub extern "c" fn exit(code: Int)`，所以消费方不必自己声明；`std.result` 保持私有（两个直接依赖不能导出同名符号），只调 `std.result` 取值族的程序要在自己的源码里写一份 `extern "c" fn exit(code: Int)`。

## `.qi` 接口产物

- **21 个包**的 `.qi` 和 `stdlib.starter` 的 `.qi` 都在版本控制里，共 **22 个**（2026-12-07 实测；17 包时是 18 个）。
- `.gitignore` 用 `*.qi` 加白名单管理：`!stdlib/packages/*/*.qi`、`!stdlib/examples/*/*.qi`。
- `stdlib/qlang.lock` 也在版本控制里。
- `check --sync-interfaces` **只校验、不重写**已存在的 `.qi`（2026-12-06 实测：源文件更新后它仍报 stale）；要重建这些产物请用 `ql project emit-interface stdlib/packages/<pkg>/qlang.toml`（写盘，且会顺带写整个 workspace 的接口）或顶层的 `ql project emit-interface stdlib`。`project emit-interface --check` 只校验，不写盘。

## 更多命令

单项检查还可以用：

```powershell
.\target\debug\ql.exe project status stdlib --json
.\target\debug\ql.exe project graph stdlib --json
.\target\debug\ql.exe project dependencies stdlib --package stdlib.starter --json
.\target\debug\ql.exe project dependents stdlib --package std.core --json
.\target\debug\ql.exe project lock stdlib --check --json
.\target\debug\ql.exe build stdlib --list --json
```

事实源：`stdlib/packages/*/src/lib.ql`、`stdlib/examples/starter`、smoke tests 和生成的 `.qi`。

相关文档：[逐包 API 与机制](../docs/design/standard-library.md)、[错误契约（`Result`/`Option`/`Int` 与 `code()` 码表）](../docs/design/stdlib-error-contract.md)、[参考指针页](../docs/reference/standard-library.md)、[已支持/未支持面](../docs/roadmap/current-supported-surface.md)、[API 设计原则](../docs/design/stdlib-api.md)。
