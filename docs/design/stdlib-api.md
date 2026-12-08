# 标准库 API：资源生命周期属于所有权

结论：标准库今天有 **16 个包、236 个 `pub fn`（154 个自由函数 + 82 个类型上的方法，实测于 2026-12-06）**、跨包重名只剩 1 对（`write`，`std.memory` 对 `std.out`）。（本文 2026-12-01 写作时的面是 10 个包、159 个 `pub fn`；此后 `std.out`、`std.input` 与 S4.0 的 `std.task`/`std.chan`/`std.atomic`/`std.thread` 落地，`std.string` 的 22 个自由函数收成 `extend String` 的方法——下面的数字若要复核，以本节为准。）这些数字指向同一个病：**自由函数承担了本该属于类型的动作**。目标面把这 154 个自由函数压到约 23 个，其余全部成为类型上的方法；`std.io` 的 18 个入口（11 个自由函数 + 7 个方法）收敛成 `File` **一个**类型，`close` 从“必须写的一行”变成“不必写的一行”。（初稿这里写的是 `File` + `FileHandle` 两个类型；**2026-12-05 订正**：`&self` 落地后拆分不再需要，`FileHandle`、`File.view`、`close_handle` 已删，见下面的再订正。）
**再订正（实测于 2026-12-05，HEAD `3691928e` 之后）**：`std.io` 今天是 **11 个自由函数 + 6 个方法 = 17 个 `pub fn`**，`FileHandle` 已删——六个动作就是 `File` 自己的方法（`is_open` / `read` / `write` / `seek` / `size` 是 `&self`，`close` 是 `move self`）。本节初稿写的“收敛成 `File` + `FileHandle` 两个类型”是 2026-12-02 的面；目标面最后落在**一个**类型上，`&self` 落地后拆分不再需要（上面那一句已就地订正）。

**2026-12-06 复测与两条被证伪的信念（先读这一块；下面正文的旧计数与旧理由都按它订正）**

复测在 `7ccd12af` 的干净工作树上做（二进制 `F:\qlang\target\stable\cargo\debug\ql.exe`）：`stdlib/qlang.toml` 是 **16 个包 + starter**（`std.task` 与 S4.0 的 `std.chan`/`std.atomic`/`std.thread` 今日计入）；`pub fn` 是 **236 = 154 自由 + 82 方法**，`lib.ql` 合计 **4990** 行；绿度 `ql test stdlib --link-input` **23 passed / 0 failed**、`ql project emit-interface --check stdlib` **17 个 `ok interface`**、`ql check --sync-interfaces stdlib` **18 行 `ok:`**（0 error）、`ql check stdlib` 退出 0。（历史：给 4 个错误枚举加 `code()` 前是 173 = 126 + 47，之后 177 = 126 + 51；2026-12-04 的 12 包 / 179 是更早快照。）旧文的 159 / 169 / 178 / 179 与 11 / 13 passed 都是更早快照的测法，逐包相加今天复算不出，只作历史。跨包重名仍只有 `write`（`std.memory` 对 `std.out`）。

**证伪一（E4）**：跨包 `var self` 写回**不丢失**。探针 `target/stdlibaudit/probes/x`——包 `probe.a` 提供 `Counter.bump(var self, delta)` 与枚举方法 `impl E { pub fn code(&self) -> Int }`，包 `probe.b` 的 `main` 做 `let e = E.A; var c = Counter.new(1); c.bump(10); return e.code() * 10 + c.get()`——`ql run --package probe.b` 退出 **81** = `7*10 + 11`：跨包既读到枚举方法返回的 7，也看到 `var self` 把 `1` 写成 `11`。限制：本轮实测的是**非泛型、无 `impl Drop` 的 struct**，泛型与带析构的类型未测；E5（同包写回可用）仍然成立。因此“跨包不能承载可变状态”的推论（E25、§3.1 没有 `bytes_written`、§5 迁移前提）不再成立；但本轮只订正文档、不迁移调用点（迁到 S4）。

**证伪二**：枚举上的 `impl E { ... }` 与 `extend E { ... }` **可用**——`target/stdlibaudit/probes/impl_enum.ql`、`extend_enum.ql` 各 `exit 2`（枚举方法返回 2），`probes/x` 里 `impl E` 的方法跨包调用返回 7。旧文“枚举方法不可用”的说法不要再引用。

**返回状态码的理由订正**：`std.test` 的断言保留 `-> Int` 不再是“没有 `Never` 就没有第二个出口”——`Never` 已落地（`test.AssertError`）；真正理由是**测试汇总协议**：`main` 把各断言状态求和当退出码（`stdlib/packages/test/src/lib.ql:6-12`；`stdlib/packages/io/tests/smoke.ql` 的 `main` 就是 `return join_status() + …`），断言因此是“可求和的失败位”而不是“程序错误出口”。规则 5 对它的豁免是“协议需要”，不是“语言缺口逼的”。

本文只回答两个问题：**一个能力该放在类型上还是放在命名空间下**，以及**资源什么时候还**。每个 API 的确切签名归 `docs/design/standard-library.md`（那份文档按包逐条列签名；写作时是 5 个 Go 风格包，今天是 **16 个包**（2026-12-06 复测）），方法机制本身归 `docs/design/builtin-methods.md`（`extend` 是内置类型方法的唯一入口）。本文不重复这两份文档的表。

用户的原话是本文的验收标准：「你的很多 API 设计的都不够简洁优雅，尽可能遵循 UNIX 设计哲学等……例如 io 相关，可以在描述符的生命周期结束时自动关闭，充分结合所有权机制」。因此本文的主干只有一条：**资源的生命周期由所有权决定，不由调用者记得调用哪个函数决定**；配套的方法是**一件事只有一个显然的写法**——不是给两三个备选。

## 0. 实测基线

下文每条关于“今天能不能跑”的断言都标 **已实测**，附探针目录与命令；没有标的一律是设计主张，不是现状。探针全部在 `target\docs-api-probe*`，仓库 HEAD `61fbcbf4`。**§1.3 与 §2.3 的逐包计数以 `target/api-audit/stdlib-head/`（`git archive HEAD stdlib` 导出的 HEAD 快照，HEAD `61fbcbf4`）为准**。**订正（2026-12-01 晚）**：本节初稿写“工作区 `stdlib/packages/io/src/lib.ql` 正被另一个会话改成 `FileHandle` + `impl Drop for File`”——那是一次**未落地**的尝试，`impl Drop for File` 已被还原，仓库 `stdlib/packages/io/src/lib.ql` 今天**没有** `impl Drop`（`Select-String 'impl Drop'` 只命中一条注释）。**这句在 2026-12-02 又反转了**：`c35b615c` 把 `impl Drop for File` 落地了，仓库今天**有**它（第十节，`target/lead/probe/io-close` 实测）。另：本文写作后在 `5d335d15` 删掉了 13 个冗余 `pub fn`（`std.string.equal`、`std.memory` 9 个、`std.array` 3 个），所以 `5d335d15` 之后的实测是 146 个 `pub fn` = 139 个自由函数 + 7 个方法，不是本文表里的 159/152；**2026-12-02 复测是 149 = 140 自由 + 9 方法**（`std.io` 的 `FileHandle` 新增 6 个方法、`File` 2 个，其余包的数没动）；表内逐函数清单保留的是 `61fbcbf4` 的面，供对照。**再订正（2026-12-02，HEAD `4c350b21`）**：`std.out` / `std.input` 两个包落地后复测是 **178 = 140 自由 + 38 方法**（12 个包）；`ql test stdlib` **13 passed / 0 failed**、`ql check --sync-interfaces stdlib` **14 行 `ok:`**、`ql project emit-interface --check stdlib` **13 个 `ok interface`**。本文其余各表里“现在”一列的计数以 `61fbcbf4` 为准，只作对照，不再是今天的面。

| # | 事实 | 结果 | 证据 |
| --- | --- | --- | --- |
| E1 | 跨包 `impl` 方法：带参数、返回元组、返回 struct 字段 | 可用 | `target\docs-api-probe`，`ql run target\docs-api-probe\pkgb` exit 0 |
| E2 | 跨包 `extend String` 方法 | **已接通**（2026-12-02 复核：`use` 到即可用；上面那列是 2026-11 的记录） | 当年 `text.bytes()` → ``unknown member `bytes` on type `String```（没 import）；2026-12-02 实测：依赖包 `extdep` 里 `extend String { pub fn size(self) -> Int { return 3 } }`，消费包 `use extdep.String.size` 后 `text.size()` 得 3，exit 42；去掉 `use` 仍报 `unknown member`。回归 `crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs:72-76` |
| E3 | 跨包把 `extend` 方法当自由函数导入再调用 | **可用**（2026-12-03 接通，与 E2 现在同一套 bridge） | 依赖包 `extend String { pub fn size(self) -> Int { return 42 } }`，消费包 `use dep.String.size` 后 `size("forty-two")` 与 `apply(size, "forty-two")` 都 exit 42；bridge 按裸名补的自由函数转发到 `__ql_bridge_method_dep_String_size`。回归 `crates/ql-cli/tests/project_run_dependency_builtin_method_values.rs`（4 条：裸名调用 / 当值 / 带参数方法 / 本地同名优先）。历史：`bytes(text)` → `imported value lowering`，消息点 `crates/ql-codegen-llvm/src/emitter.rs:7065` |
| E4 | 跨包 `var self` 写回 | **2026-12-06 探针证伪：可用** | `target\docs-api-probe9`：`lib.Handle.bump(var self)` 加 10，调用方读回仍是 1，exit 40 |
| E5 | 同包 `var self` 写回 | 可用 | `target\docs-api-probe7`：`impl Counter.bump(var self)` 后读回 42，exit 21 |
| E6 | `defer <方法调用>` | ~~编译器 ICE~~ **已修**（2026-12-01） | 历史：`target\docs-api-probe10` 的 `defer file.close()` 曾 panic `crates\ql-codegen-llvm\src\renderer.rs:8650` `prepared bool guard lowering … should only render supported loadable guard expressions`。现况：`target/api-audit/c04-defer-method` 的 `defer file.close()` **exit 0** |
| E7 | `defer <自由函数调用>`（返回 `Int` 或 `Void`） | 可用 | `target\docs-api-probe4`：`defer close_file(file)` 运行 exit 0，`out3.txt` 内容 `xyz`；`target/api-audit/probe/q34-io-close-file` 同型 exit 0 |
| E8 | `File` 类型 + `impl` 方法端到端（跨包） | 可用 | `target\docs-api-probe4`：`open`/`is_open`/`write`/`close`，`out.txt` 内容 `abc`；`target/api-audit/probe/q15-io-open` exit 0 |
| E9 | 通过类型名调用关联函数 `Type.method(...)` | **可用**（2026-12-01 修复） | `ramdon_tests/executable_examples/75_sync_associated_function_calls.ql` exit 42；`crates/ql-typeck/tests/associated_calls.rs`；`tests/codegen/pass/associated_function_calls.ll` |
| E10 | 跨包 struct 字段读取与字面量构造 | 可用（**无封装，且无法封装**） | `target\docs-api-probe9`：`handle.token`、`Handle { token: 11 }` 均 exit 0。`target\docs-api-probe14` 补测：`struct Sealed { open_value: Int, hidden: Int }` 的 `hidden` 跨包读得到（exit 2），`Sealed { open_value: 9, hidden: 9 }` 跨包构造成功；**`pub` 写在字段上直接是语法错误**（`expected field name`），所以今天**没有任何语法能把字段标成私有**——`File.handle` 的私有性只能靠约定 |
| ~~E11~~ | ~~`Option[T]` 跨包返回~~ | **已推翻** | 原数据 `target\docs-api-probe11` → `does not support return type `std.option.Option[Int]` yet`，但那个包的 `[dependencies]` 里没写 `std.option`——诊断说“不支持返回类型”，真因是包不在依赖图（§2.4 第 6 条）。加上依赖后可用：`target\lead\probe\optx` exit 42、`target\errdoc\probes\resstruct4266` exit 42。**本文旧版的规则 4/5 建在这一条上，因此一并作废。** |
| E12 | 元组跨包返回（`(String, Int)`） | 可用 | `target/api-audit/probe/q16-io-readfile`：`std.io.read_file` exit 0（`read_all` 这个名字在 `std.io` 里不存在；**2026-12-02 实测**：`std.input` 有 `read_all() -> Option[String]`） |
| E13 | `move self` 与移动后使用诊断 | 可用 | `target\docs-api-probe9` → ``local `owned` was used after move`` / `consumed here by `move self` method `release`` |
| E14 | `impl[T] Vec[T]` 同包可用、跨包不可用 | 部分可用 | `target\docs-api-probe6`：同包 exit 0；跨包 `unknown member `is_empty` on type `Vec[Int]``，且泛型体被复制进消费包后 ``unresolved value `malloc`` |
| E15 | `extend [T; N]` | 检查过、生成失败 | `target\docs-api-probe8` → `does not support receiver parameter type `T` yet`。**2026-12-01 收窄**：报错原文是 `requires concrete array length for receiver parameter type`，而定长实例 `extend [Int; 3]` **可用**（E16、`target/api-audit/probe/q29-array-extend-local` exit 6）——坏的只有 `N`/`T` 未定长的那一支 |
| E16 | `extend [Int; 3]` + `var self` 原地写 | 可用 | `target\docs-api-probe8`：`values.fill_with(7)` 后 `values[2]` 为 7，exit 2 |
| E17 | `extend *mut Int` 上的读/写方法 | 可用（同包） | `target\docs-api-probe5`：`typed.poke(42)`/`typed.peek()`，exit 0 |
| E18 | `let freed = free(block)`（`free` 返回 `Void`） | 生成失败 | `target\docs-api-probe4` 首版 → clang `void type only allowed for function results` |
| E19 | 5 对跨包重名（**2026-12-02 实测：今天只有 1 对——`write`，`std.memory` 对 `std.out`；旧表那五对已随 `std.string` 的方法化与 `std.memory` 的删除消失**） | 裸名程序级失败，别名可绕开 | `target/api-audit/probe/q26-collide-bare`：两个包都 `use … len`（裸名）→ `ql check` exit 0、`ql run` 报 ``found conflicting direct dependency public function imports for `len``；`target/api-audit/probe/q25-name-collision`：两个**不同别名**（`use std.array.len as array_len` + `use std.string.len as string_len`）**exit 5 通过** |
| E20 | `use … as …` 别名能否绕开重名 | **能**（2026-12-01 订正；本文旧版记“不能”，已过时） | 同上 `q25-name-collision` exit 5。**别名只绕开调用点，绕不开符号表本质**：规则 10 仍要求“跨包 `pub fn` 名字全局唯一”（E19 的裸名形态仍是硬错误），且别名让每个调用点多一个无信息量前缀（§1.2 结论） |
| E21 | 只导入其中一个包的同名导出 | 可用 | 同 E19 探针第二轮，`ql run` exit 0 |
| E22 | 基线绿度 | 绿（**在 HEAD 快照上测**） | `target/api-audit/stdlib-head` 快照上：`ql test stdlib` → `11 passed; 0 failed`；`ql project emit-interface --check stdlib` → 11 个 `ok interface`。**2026-12-02 实测（工作树 HEAD `4c350b21`）**：`ql test stdlib` → **13 passed; 0 failed**，`ql check --sync-interfaces stdlib` → **14 行 `ok:`**，`ql project emit-interface --check stdlib` → **13 个 `ok interface`**。**注意**：2026-12-01 的工作树同时有其它会话在改 `stdlib/packages/io`，工作树上同一条命令当时为 exit 1（`io/src/lib.ql:784:12: the destructor drop cannot be called; it runs automatically when the value leaves scope`），本文所有绿度断言都以 HEAD 快照为准 |
| E26 | `defer` 的参数里带 `String`（字面量或变量，同包跨包都一样） | 检查过、生成失败 | `target\docs-api-probe13`：`defer note_local("x")` 与 `defer note_text("x")`（跨包）都报 `LLVM IR backend foundation does not support cleanup lowering yet`；`defer note_int(3)`（`Int` 参数）exit 0，`defer take_token(token)`（跨包 struct 参数）exit 0。**纠正 `docs/design/destructors.md` 的一条归因**：它记“`defer` 里调跨包函数被拒”（`py_writefile_direct.ql`），真因是那个探针的参数是 `String`，不是跨包 |
| E23 | §3.1 的 **NOW 面完整落地**：`File { handle }` + `is_open`/`read`/`write`/`size`/`close` + `open`/`close_file`/`write_file`/`exists`，跨包调用 | 可用 | `target\docs-api-probe4`：`write_file` 写 5 字节 → `exists` 为真 → `open("rb")` → `read` 读回 5 → `size` 为 5 → `close` 返回 0，`ql run target\docs-api-probe4\app` exit 0 |
| E24 | `var self` 方法经不可变绑定调用 | 检查期报错（不是静默） | 同 E23 的一次中间态：`let writer = open(...); writer.write(...)`（方法为 `var self`）→ ``cannot call a `var self` method through immutable binding `writer`; declare it with `var` `` |
| E25 | 跨包把 `var self` 写回用于“累加已写字节数” | 不可用，故 NOW 面不承载可变状态 | 同 E4：`var` 绑定 + 跨包 `var self` 写回仍丢失（exit 40）；E24 是同一件事的检查期形态。**2026-12-06 订正：本格依据的 E4 已被探针证伪（见文首），`bytes_written` 在 S4 迁移面可做，本轮只改文档不改调用点。**§3.1 的 NOW 面因此**没有** `bytes_written` |

E19/E20 是本文整篇设计的起点：**重名不是调用点的问题，是导入符号表的问题**。别名能在调用点绕过去（E20），但绕不开两件事：**裸名导入仍是硬错误**（E19），以及别名让每个调用点都多一个没有信息量的前缀——底层病因（两个包的 `pub fn len` 都进了同一个扁平命名空间）一点没动。

## 1. 诊断

### 1.1 一个病，三个症状

16 个包共 **236 个 `pub fn`（154 个自由函数 + 82 个类型上的方法，实测于 2026-12-06，HEAD `7ccd12af`）**：自由函数逐包 core 16、option 10、result 12、array 12、test 6、string 2（`adopt`、`join`）、io 11、memory 17、strconv 6、hashmap 15、out 12、in 4、task 3、chan 9、atomic 17、thread 2；方法逐包 string 21（`extend String`）、array 10、io 7、out 10、hashmap 2、strconv 1、chan 9、atomic 22。（`176` 是上一轮的面；`string` 后来加了 `cell`/`set_byte` 两个方法、`join` 改成泛型数组形态后仍是自由函数。）另计 `pub struct` 8 个、`pub enum` 8 个。下表的逐函数清单是 2026-12-01 `61fbcbf4` 的面（10 个包、159 个 `pub fn`），作为当时的快照保留。历史订正（按时间顺序，均已过时，只作记录）：**订正（2026-12-01 晚）**：本文写作后 `5d335d15` 删掉 13 个冗余 `pub fn`（`std.string.equal`、`std.memory` 9 个、`std.array` 3 个），当时的实测是 146（139 自由 + 7 方法）。**订正（2026-12-02 实测）**：今天是 **149 = 140 自由 + 9 方法**（io 从 11+6 变成 12+8，其余包未动；`std.array` 22、`core` 16、`hashmap` 15+1、`io` 12+8、`memory` 20、`option` 10、`result` 12、`strconv` 6、`string` 21、`test` 6）。**再订正（2026-12-02 实测，HEAD `4c350b21`，12 个包）**：**178 个 `pub fn` = 140 个自由函数 + 38 个类型上的方法**；逐包“自由 / 方法”：`core` 16/0、`option` 10/0、`result` 12/0、`array` 22/0、`test` 6/0、`string` **1/18**、`io` **12/8**、`memory` 20/0、`strconv` 6/0、`hashmap` 15/1、`out` **16/11**、`in` **4/0**。另计 `pub enum` **8** 个（`MapError`、`IoError`、`OpenMode`、`SeekFrom`、`Option`、`Result`、`ParseError`、`CapacityError`），“`pub enum` 只有 4 个”只对 `61fbcbf4` 成立。

症状一，**类型信息被编码进函数名**：`abs_int`、`clamp_int`（已在上一次迁移删掉）之后仍然留着 `byte_at` 这类以接收者命名的形制（旧版此处举 `text_len`，但那个名字从未落地，HEAD 是 `len`），以及 `map_new`/`map_get`/`map_insert`（**13 个** `map_*` 自由函数，另有 1 个方法 `MapIntInt.free`；`Select-String '^pub fn map_'` 全库实测 15 = hashmap 13 + result 2 个 `map_ok`/`map_err`）、`box_new`/`box_get`/`box_set`/`box_pointer`/`box_release`、`block_new`/`block_address`/`block_size`/`block_is_empty`/`block_release`、`vec_new`/`vec_len`/`vec_capacity`/`vec_is_empty`/`vec_at_or`/`vec_push`/`vec_pop`/`vec_clear`/`vec_free`（**这一族已按本文删掉**：2026-12-05 起 `Vec[T]` 的表面是 `impl[T] Vec[T]` 的 10 个方法，`new` / `&self` 的 `len`·`capacity`·`is_empty`·`at` / `var self` 的 `set`·`push`·`pop`·`clear` / `move self` 的 `free`，只剩 `vec_alloc` / `vec_release` 两个非泛型分配器入口；上列名字保留作当时的证据）。接收者类型在名字里重复了一遍，而调用点本来就知道它是什么。四族前缀合计 **35 个**自由函数（`map_*` 13 + `box_*` 5 + `block_*` 5 + `vec_*` 12，`Select-String '^pub fn (map_|box_|block_|vec_)'` 逐包实测），它们全部是 `(a)` 列“本该是方法”的那一类。

症状二，**接收者被写成第一个参数**：`std.memory` 的 `read[T](pointer: *mut T) -> T`、`write[T](pointer: *mut T, value: T) -> Int`、`get[T](pointer: *mut T, index: Int) -> T`、`set[T]`、`fill[T]`、`swap[T]`、`at[T]`、`release[T]`、`realloc_typed[T]`——每一个的第一个参数都是“被操作的那个东西”。这就是“本该是方法”的定义。全库这样的函数**39 个**（`core` 16、`memory` 7、`strconv` 4、`array` 12；逐包按源码行实测，见 `target/api-audit/report.md` 的 B11 行），而写作时只有 7 个方法（2026-12-02 复测是 9 个；**再订正（2026-12-02 实测）**：`std.memory` 的 `at`/`get`/`set`/`fill`/`swap`/`realloc_typed` 已删，今天 20 个函数里“接收者作第一参数”的是 `read`/`write`/`release` 三个；方法总数已是 38，且不再只长在 `io`/`hashmap` 上）。

症状三，**同一个概念在不同包里起了同一个名字**，于是同一个程序不能同时用两个包（E19）。这五个名字是自由函数承担类型动作的直接后果：只要它们是 `arr.len()` / `text.len()`，它们就不占全局符号表。

### 1.2 五名冲突表

| 名字 | 冲突包 | 今天在各自包里的签名 | 它其实是 | 目标归属 |
| --- | --- | --- | --- | --- |
| `len` | `std.array` / `std.string` | `len[T, N]([T; N]) -> Int` / `len(String) -> Int` | 两个接收者的各自属性 | `arr.len()` / `text.len()` |
| `is_empty` | `std.array` / `std.string` | `is_empty[T, N]([T; N]) -> Bool` / `is_empty(String) -> Bool` | 同上 | `arr.is_empty()` / `text.is_empty()` |
| `contains` | `std.array` / `std.string` | `contains[T, N]([T; N], T) -> Bool` / `contains(String, String) -> Bool` | 同上 | `arr.contains(x)` / `text.contains(pat)` |
| `index_of` | `std.array` / `std.string` | `index_of[T, N]([T; N], T) -> Int` / `index_of(String, String) -> Int` | 同上 | `arr.index_of(x)` / `text.index_of(pat)` |
| `at` | `std.array` / `std.memory` | `at[T, N]([T; N], Int) -> Option[T]` / `at[T](*mut T, Int) -> *mut T` | 同上 | `arr.at(i)` / `ptr.at(i)` |

> **2026-12-02 实测：上表五行今天全部不成立。** `std.string` 的 `len`/`is_empty`/`contains`/`index_of` 已变成 `extend String` 的方法（方法不占自由符号表），`std.memory` 的 `at` 已删，`std.array` 的 `index_of` 回 `Option[Int]`。全库今天只有一对自由函数重名：`write`（`std.memory` 的 `write[T](pointer: *T, value: T) -> Int` 对 `std.out` 的 `write(text: String) -> Option[Int]`），实测 `ql run` 不能同时裸名导入两者。下表与紧接着的“结论”保留作写作时的诊断记录。

**结论**：五对重名没有一个是“两个包恰好用了同一个词”，全部是**同一个名字在不同接收者上的重载**——而这门语言今天只有函数重载（`a93fbf1a` 起）与方法不支持重载的反向组合：类型维度的区分恰好只在方法位置可用，而库把这类能力全写成了自由函数。**别名只在调用点层面绕得过去**（E20 订正：`q25-name-collision` 两个别名 exit 5 通过），但绕不开符号表——冲突仍发生在“直接依赖的 `pub fn` 名字”层面（E19 的裸名形态是硬错误）；而且别名会让每个调用点都背上一个没有信息量的局部名（`string_len(text)` 与 `len(text)` 差一个前缀，读者仍要靠参数猜）。

修复只有两条路，且互为先后：

1. **方法化**：把 5 个名字（以及整个“接收者作第一参数”的面）搬到类型上。方法名不占全局 `pub fn` 命名空间，冲突消失，调用点也变短。**这条路今天只剩半程可走**：`extend` 跨包可见性已接通（E2 订正，2026-12-02），内置类型也能写方法了；剩下的缺口是 E4（跨包 `var self` 写回静默丢失）与 E3（把 `extend` 方法当自由函数导入后仍无法生成代码）。`impl` 侧跨包一直可用（E1），所以名义类型（`File`、`Map`、`Block`、`Box`）与内置类型今天都能方法化，写回型方法要避开跨包。
2. **包限定调用**：`std.array.len(values)` 直接点名。`ql check` 过、`ql run` 报 `cannot lower unresolved names`（`docs/design/standard-library.md` §6 第 4 条）。这是解除“跨包名字必须全局唯一”的唯一一条替代路，也是 `standard-library.md` 排在第一位的语言缺口。**纠正（2026-12-05 实测）**：别名形态已可用——`use std.array as array` 之后 `array.len(values)`、`use std.core` 之后 `core.max(39, 30)`、`use <dep> as <alias>` 之后 `<alias>.f(...)` 在**项目模式**都能 `ql run` 通过（探针 `target/lead13/q13` 退出 40、`target/lead13/rule10` 退出 72）；只有**不起别名写全 `std.array.len(...)`** 仍报 `cannot lower unresolved names`（即使已 `use std.array`），单文件模式里别名形态报 ``imported value lowering yet``。规则 10 因此只剩“扁平同名导入”这一个形态。

两条都不在时，库只有一条临时规则可守：**跨包 `pub fn` 名字全局唯一**（`standard-library.md` §4 已定为规则）。本文把它降级为临时约束并给出精确的删除条件（§2 规则 10、§4 第 4 步）。

### 1.3 逐包导出面分类

`(a)` = 类型主导，应当成为方法；`(b)` = 需要命名空间，留在自由函数；`(c)` = 真正自由，两可都不重要。分类标准见 §2 规则 1。

| 包 | `pub fn` | (a) 类型主导 → 方法 | (b) 命名空间 → 自由函数 | (c) 真正自由 | 归零后剩 |
| --- | --- | --- | --- | --- | --- |
| `std.core` | 16 | 16（`abs`、`min`、`max`、`clamp`、`sign`、`compare`、`diff`、`distance`、`div`、`rem`、`sum`、`product`、`average`、`min_of`、`max_of`、`median`） | 0 | 0 | 0 |
| `std.option` | 10 | 9（`is_some`、`is_none`、`unwrap_or`、`unwrap`、`expect`、`map`、`and_then`、`filter`、`or`、`flatten` 中除构造外的全部） | 0 | 1（`flatten`/`and_then`：把 Option 变成 Option 的组合，方法化后仍是 `v.and_then(f)`，作为自由函数不指认接收者） | 1 |
| `std.result` | 12 | 12 | 0 | 0 | 0 |
| `std.array` | 22 | 22（10 个数组 helper + `Vec[T]` 的 10 个方法 + `vec_alloc` / `vec_release`；2026-12-05 方法化后 `vec_*` 自由函数 11→0） | 0 | 0 | 0（`Vec` 见 §2 规则 11 的例外） |
| `std.test` | 6 | 0 | 0 | 6（断言没有接收者：两个值之间的事实） | 6 |
| `std.string` | 22 | 21（`len`、`is_empty`、`byte_at`、`order`、`starts_with`、`ends_with`、`index_of`、`contains`、`concat`、`slice`、`last_index_of`、`repeat`、`trim`、`to_upper`、`to_lower`、`join`、`join_tail`、`join_two`、`replace`、`split_count`、`split_into`） | 0 | 1（`equal` 直接删：`==` 已支持 `String`，见 §2 规则 6） | 0 |
| `std.io` | 17（11 自由 + 6 方法；**2026-12-02 实测 20 = 12 自由 + 8 方法**） | 写作时 6 个 `File` 方法（`is_open`/`read`/`write`/`seek`/`size`/`close`）；2026-12-02 落地后这 6 个在 `FileHandle` 上，`File` 另有 `close`/`view` 两个 | 10（`open` 构造 + `close_file` 过渡替身 + `write_file`/`read_file` 两个整文件糖 + 6 个路径操作 `exists`/`remove_file`/`rename_file`/`create_dir`/`remove_dir`/`join_path`；`close_file` 在“归零后剩”列按规则 9 删掉，故该列是 9 + `free_string` = 10） | 1（`free_string`；按规则 8 的 `String` 豁免**保留**，不随析构消失——本格的旧文案写“随析构消失”，与下方正文自相矛盾，已订正） | 10（`close_file` 随规则 9 删） **再订正（实测于 2026-12-05）**：`std.io` 今天 **17 = 11 自由 + 6 方法**，六个方法都在 `File` 上（五个 `&self` + `close(move self)`），`FileHandle` / `view` 已删，所以“2026-12-02 实测 20 = 12 自由 + 8 方法”那一格是历史值。 |
| `std.memory` | 29 | 25（`read`、`write`、`get`、`set`、`fill`、`swap`、`at`、`release`、`realloc_typed`、`type_size`、`alloc`、`alloc_zeroed` 12 个 → `*mut T`/`*mut U8` 方法；`zero_bytes`/`copy_bytes`/`move_bytes` 3 个同属 `*mut U8` 方法；`box_*` 5 → `Box[T]` 方法；`block_*` 5 → `Block` 方法） | 4（`alloc_bytes`、`alloc_zeroed_bytes`、`realloc_bytes`、`release_bytes`：只有“要多少字节”，没有接收者） | 0 | 4 |
| `std.strconv` | 6 | 6（`format_int_radix`、`format_int`、`format_hex`、`format_bool` → `Int.to_text(radix)`；`parse_int_radix`、`parse_int` → `text.parse_int()`） | 0 | 0 | 0（见 §2 规则 11 的阻塞） |
| `std.hashmap` | 16（15 自由 + 1 方法 `free`） | 14（13 个 `map_*` + 方法 `free`） | 0 | 2（`hash_int`、`hash_string`：散列是把值映成 `Int` 的纯函数，没有接收者） | 2 |
| **合计** | **159**（152 自由 + 7 方法） | **134** | **14** | **11** | **23** |
> **2026-12-02 实测：上表 `pub fn` 列是 `61fbcbf4` 的面。** 今天的逐包数见 §1.1 的再订正（236 = 154 + 82、16 个包）。逐包变化：`std.string` 只剩 1 个自由函数 `join`，其余 18 个进了 `extend String`；`std.memory` 从 29 降到 20（`at`/`get`/`set`/`fill`/`swap`/`zero_bytes`/`copy_bytes`/`move_bytes`/`realloc_typed` 已删）；`std.array` 从 25 降到 22，且 `first_or`/`last_or` 已删；新增 `std.out` 27（16 自由 + 11 `Line` 方法）与 `std.input` 4。下表的三列分类账（`(a)`/`(b)`/`(c)`）是写作时的账，**没有按今天重算**。（2026-12-06 复测：13 包、177 = 126 + 51；见文首。）

两列的口径必须说清，否则 23 这个数会被误读：**`pub fn` 列是 `61fbcbf4` 时点的计数（152 自由 + 7 方法，见 §1.1）**；`(a)+(b)+(c)` 逐行等于该行的 `pub fn` 总数，合计 `134+14+11 = 159` ✓。**`归零后剩` 是“规则 1–3 落地后仍是自由函数的 `pub fn` 名字数”**（`std.test` 6 + `std.io` 10 + `std.memory` 4 + `std.hashmap` 2 + `std.option` 1 = 23）。`(c)` 列里 `std.string` 的 `equal` 是被规则 6 直接删掉的，不计入剩余；`std.io` 的 10 里 **`free_string` 在析构落地后仍然存在**（见 §2 规则 8 的修正：`String` 今天保持可复制、由调用方手动 `free_string` 释放，且 2026-12-05 起释放入口 fail-closed；它没有 `Drop`，所以 `free_string` 是它今天的唯一出口——这是**过渡形态**，P2 改成非复制 + `Drop` 后会删掉 `free_string`，见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)），因此 23 是 **P2 之前**的稳态数，不是过渡数。**与本文旧版的差异**：旧表写“合计 155 / `(a)`133 / 归零后剩 21”，但旧 `pub fn` 列逐格相加只有 153（`std.io` 记 13、`std.hashmap` 记 16 且把方法混进自由函数列），155 与 21 都无法从表里复算；2026-12-01 按 HEAD 快照重算后为 159 / 134 / 23。**再订正（2026-12-02 实测，12 个包）**：`pub fn` 总数是 **178 = 140 自由 + 38 方法**；`(a)`/`(b)`/`(c)` 与“归零后剩”算的是“规则落地后剩几个名字”，与今天多出 `std.out`/`std.input` 无关，因此没有按今天重算——要今天的逐包计数看 §1.1。

`std.io` 的 10 与 `std.memory` 的 4 是本文最重要的两行：**`io` 的文件重读取者收敛后只剩 6 个文件方法 + 6 个路径函数 + 1 个 `open` + 2 个整文件读写糖**（已迁，§3.1；今天这 6 个方法全在 `File` 上，`File` 自己留 `close`；**2026-12-05 订正**：这里旧句写“6 个 `FileHandle` 方法 + `File` 的 `close`/`view`”，`FileHandle` 与 `view` 已删），`close_file` 随规则 9 删除；**`memory` 的 29 个函数收敛到 4 个分配器原语 + 3 个类型上的方法组**，且 `release`/`box_release`/`block_release` 从“每个类型各一个函数”变成“析构替你调用”。
**再订正（实测于 2026-12-05）**：这里“6 个 `FileHandle` 方法 + `File` 的 `close`/`view`”已是历史——`FileHandle` 没了，6 个方法连同 `close` 都在 `File` 上（17 个 `pub fn`），`close_file` 按设计保留。

分类里唯一需要解释的是 `test`：`assert_eq(left, right)` 有两个“接收者”，没有谁是主语，方法化会把主语错置成 `left.assert_eq(right)`，读起来像“left 断言自己等于 right”。所以 6 个断言留在自由函数，这是 `(c)`，不是“还没轮到”。

## 2. 规则

十一条，按次序执行；有冲突时序号小的胜。

1. **接收者决定形态**。第一个参数就是被操作的那个值，且读作“在这上面做一件事”的，做成方法（`impl` 或 `extend`）；否则留自由函数。判断只需问一句：“调用点的读者能不能从接收者推出发送者？”能，就是方法。`abs(value)`→`value.abs()`；`read(pointer)`→`pointer.read()`；`map_get(map, key, fallback)`→`map.get(key, fallback)`；`assert_eq(a, b)`→留（没有主语，见 §1.3）。
2. **名字里不带类型，也不带 `get_`**。`len` 不是 `len_array`，`map_len` 不是 `map|len`，`box_get` 不是 `box_get_value`。类型由接收者给出；这是 152→23 的主要来源，也是 `std.core` 从 `abs_int`/`clamp_int` 这一代走过来的同一条路。已有的 `map_*`/`box_*`/`block_*`/`vec_*` 前缀全部删除（`standard-library.md` §4 已定同一口径）。
3. **动词管动作，名词管属性**。动作是 `open`/`close`/`read`/`write`/`insert`/`remove`/`push`/`pop`/`trim`/`sort`/`parse`；属性是 `len`/`is_empty`/`is_open`/`capacity`/`size`。属性不加 `get_`，动作不加 `_all`/`_file_bytes`/`_contents` 这类修饰——修饰语只在**确实是另一个动作**时出现（`read` 与 `read_file` 是两个动作：一个有缓冲区，一个替你分配）。
4. **构造是 `open`/`new`，不是一对返回值**。构造能力只有一个入口，名字是动词或 `new`：`open(path, mode) -> Result[File, IoError]`、`new(capacity) -> Map`、`box_new(value) -> Box[T]`。构造**不返回 `(T, Bool)`**——那让每个调用点都要写 `let (f, ok) = …; if !ok { … }`，而构造失败只有一种处理方式；也不返回“一个偷偷关着的句柄 + 一个属性”，那是本文上一版的旧形态，已废（理由见规则 5）。构造失败就是一个 `Result` 的 `Err`，`Err` 里是包定义的错误枚举（§2.2 第 1、2 条）。**不许**第三种：`open_or(path, mode, fallback_file)`。

   **注意新旧无法并存**：`open` 从返回 `File` 改成返回 `Result` 不能用重载过渡（跨包桥函数名不带参数特征，`invalid redefinition of function `__ql_bridge_libp_open``，§2.3），所以构造的换形与它的调用点是同一个提交。
5. **能失败的动作返回 `Result[T, E]`，取不到值的读取返回 `Option[T]`，不再有第三种形态**。

   一句话分工：**动作没做成、而且呼唤者可能还想知道为什么没做成**，用 `Result[T, E]`；**读取的那个位置本来可能就没有东西**，用 `Option[T]`。前者的 `E` 是包定义的枚举（§2.2），不是 `Int`、不是 `Bool`。

   从上一版改过来的只有一件事：“目标形态”变成了“今天就要写的形态”。旧推理的根是“`Option`/`Result` 不能跨包”（E11），而那条已经不成立：`Option[Int]` 作返回类型跨包用（`target\lead\probe\optx` exit 42）、`Result[Int, Int]` 跨包（`target\lead\probe\resx` exit 42）、**包定义的错误枚举作 `E` 跨包**（`target\lead\probe\errpkg` exit 42，`target\errdoc\probes\errresult` exit 42）、`Result` 整体作实参与枚举作实参也跨包可用（`target\errdoc\probes\enumarg`、`\errhelp` exit 42）、包定义的 `struct` 作 `Result`/`Option` 的参数可用（`target\errdoc\probes\resstruct4266` exit 42）、包定义的枚举上的 `impl` 方法跨包可用（`target\errdoc\probes\methodres`、`\enummethod` exit 42）。实测于 2026-12-01，`target\lead3\debug\ql.exe`，命令 `ql run <目录>`，退出码即结果。

   **左右分界标准**（不靠感觉）：把返回值的类型写成 `E` 无法表达的那种“匊坏吧”态是错的——`div` 除数为 0 时**商不存在**，所以是 `Option[Int]`（不是 `Result`：没有“哪一步没做成”可说）；`read` 读不到时**动作没做成、且原因有分类意义**，所以是 `Result`。同一个包里两种都有正常例子：`std.io.File.size`（2026-12-05 之前是 `std.io.FileHandle.size`）、`std.array.at`、`std.hashmap.map_get` 是 `Option`；`std.io.open`、`std.array.vec_push`、`std.strconv.parse_int` 是 `Result`（写作时举的是 `std.array.first` 与 `std.array.push`；**2026-12-02 实测**：`first` 从未落地、`push` 从未存在，`array` 今天叫 `at` 与 `vec_push`）。逐包清单在 §2.3 的表里。

   **`(T, Bool)` 与状态码 `Int` 的归属**：两者都不再是公共面上的失败报告形态。`(T, Bool)` 不行的理由不是“容易忘记看第二个”这种清洁感问题，而是**它把两个不同的错误压成一个 `False`**：`parse_int` 回 `(0, false)` 时，呼唤者分不出“空串”与“非数字”。状态码 `Int`（`0` 成功 / `-1` 失败 / `-1` 以外的负数或正数）只允许出现在**包住一个 C 函数且没有更好类型的那一层**（`extern "c"` 声明与包内 helper），和**进程退出码**——后者只在错误枚举上的 `impl … { pub fn code(self) -> Int }` 里出现（§2.2 第 5 条，`target\errdoc\probes\enummethod` exit 42）。

   **三个边界**（全文 §2.4）。**（i）（ii）已于 2026-12-02 复核后作废**：（i）旧版写“`?` 不传播”——今天 `?` 在同包、跨包都能传播（`crates/ql-typeck/src/typing.rs:2454` `check_question`；`ramdon_tests/executable_examples/83_sync_result_question_mark_across_packages.ql` 与 `84_sync_generic_enum_question_mark_unit_error.ql` 都 exit 42；`crates/ql-cli/tests/project_check_dependency_question_mark.rs` 3 passed；MIR 的早退边与清理见 `2d711e9a`、`8aec9b99`）。只有“`?` 在 `defer` 里”仍被拒（`docs/design/syntax.md:1205`，后端限制，2026-12-08 复核仍在；另有“函数不可失败”“跨 fallible 枚举种类”两个类型检查边界，见 §2.4 第 1 行）。（ii）旧版写“嵌套枚举模式不 lower”——`crates/ql-codegen-llvm/src/emitter.rs:4951-4990` 的 `enum_payload_pattern_binds_only` / `nested_enum_payload_binds_only` / `supports_destructuring_bind_pattern` 已把嵌套载荷变体模式纳入可 lower 面。（iii）旧版写“`Void` 不能作 `T`”——**2026-12-04 起支持**：`Result[Void, E]` 能声明、能构造（`Result.Ok(())`）、能跨包导出；`Void` 载荷 lower 成零尺寸载荷，`Result[Void, Int]` 的布局是 `{ i64, [0 x i8] }`，与“无字段变体”同尺寸同对齐（实测 `target\lead10\probe-rv3` exit 7；回归 `ramdon_tests/executable_examples/98_sync_result_void_payload.ql`、`tests/codegen/pass/result_void_payload.ll`、`crates/ql-cli/tests/project_run_dependency_result_void.rs`）。所以“只会失败、没有返回值”的动作（`close`、`remove_file`）可以写成 `Result[Void, E]` 而不再回占位 `0`；`std.io` 已于 2026-12-04 迁移（`95d1e8db`：`remove_file`/`rename_file`/`create_dir`/`remove_dir` 回 `Result[Void, IoError]`，跨包再导出由 `dac58735` 的工程测试覆盖）。（`Void` 作局部、参数、结构体字段仍被拒，见下）这三条原本都是写法规约、不是设计变更，今天全部消失；签名不变。

   **迁移与样例**：四步迁移形状与逐包表在 §2.3，同一件事的两个可运行版本在 §2.5（哨兵版 exit 42、`Result` 版 exit 42、`Result` 的失败路径 exit 1）。以下几行本文的旧拓展直接作废：§3.1 的 `open -> File` + `is_open`（**2026-12-02 起这条已经落地**，见第十节；保留作迁移前描述）、§3.4 的 `index_of -> (Int, Bool)` 与 `at -> (T, Bool)`、§3.5 的 `byte_at -> (Int, Bool)`、§3.7 的 `parse_int -> (Int, Bool)`、§5 的“不做错误层次”——它们保留作**迁移前的现状描述**，但不再是目标。

   **不许**：为了避开 `match` 而给每个动作再加一个“不报错的点拿版”（`try_read`、`read_or`）。一个动作一个入口，错误就在返回值里，不在同名变体里。

   **一个必须知道的实测后果**：`-1` 哨兵会**污染进程退出码**——`index_of("abc", "z")` 返回 `-1`，而 `ql run` 的退出码就是程序返回值，所以整个进程 exit **-1**（`target/api-audit/probe/q11-string-index-of`）。这是规则 5 反对在公共面用 `-1` 的第二个理由：它不只丢信息，它还会把“查不到”变成“程序失败”。
6. **语言已有的能力不包装**。`String` 的 `==` 已能生成代码（`docs/design/standard-library.md` §6 第 3 条记 `integer, float, bool, or string equality` 支持），所以 `std.string.equal` 删除；`!`、`&&`、`||`、`^` 覆盖的布尔运算不包装（`standard-library.md` §4）；`for` 累加不包装成 `sum` 以外的名字。
7. **所有权决定谁释放，`var self`/`move self` 决定能不能改**。一个函数返回一个“需要还的东西”（堆块、句柄、映射），**所有权归调用者**，这是今天的唯一事实（`std.string` 头注释逐字写明 “the language has no destructor and no ownership transfer for a foreign block, so the caller owns whatever a function here returns”）。今天调用者用“记得调用 `free_string`/`box_release`/`close`”来履行它——这句话就是缺陷本身。目标是**绑定离开作用域时自动归还**，`close`/`free`/`release` 不再是 API 的一部分。修改接收者用 `var self`，消耗接收者用 `move self`；`move self` 已可用且有诊断（E13）。
8. **析构 = 作用域出口归还，没有 `close` 的调用点**。`File` 的值在作用域结束（或移到别的作用域）时 `fclose`，`Box[T]` 在作用域结束时 `free`，`Map` 在作用域结束时释放三个数组。显式提前归还是**另一个意图**，只保留一个入口：`close(move self) -> Int`，它消耗值，之后再用就是 `used after move`（E13 的同一机制）。**依赖标注（写作中途已落地）**：`docs/design/destructors.md`（写作时 368 行，2026-12-02 已 430 行）在本文写作期间出现，方向与本节一致但有三处必须对齐：（i）它用 `trait Drop` + `impl Drop for X` 承载析构，而不是本节原先设想的“库自己声明一个方法”；（ii）它把“实现了 `Drop` 的类型自动失去复制语义”定为规则（它的第八节，且**不加任何新语法**，复用 `ql-borrowck` 的移动诊断 —— 这正是 §3.1 后果 1 要求的前置条件，本文不再单列为待决）；（iii）它当时**保留 `String` 的可复制、不析构**（它的第七节）。当时给的理由是"`String` 可复制 + 有析构在语义上不可同时成立，改 ABI 的代价太大"——2026-12-06 该节已翻转为**两段式决策**，**ABI 论据撤回**（布局 `{ ptr, i64 }` 16 字节不变，跨包接口是文本 `.qi` v1，真实成本是六个缺失机制）。所以 `impl Drop for String` 在今天仍不被允许，`free_string` 保留到 P2；两段式目标见 [String 所有权计划](../plans/2026-12-05-string-ownership-plan.md)。`String` 这个例外是**本文规则 7 的唯一豁免**：它是“携带堆指针但生命周期不归所有权”的已知代价，标准库只能继续用手动 `free_string` 描述它。**状态订正（2026-12-01）**：本段旧版记“`CleanupKind` 今天只有 `Defer` 一个变体”“规则 8 的 TARGET 形态是设计主张，未实现”——**两处都已过时**。`crates/ql-mir/src/scope.rs` 的 `CleanupKind` 现在有 `Defer { expr }` 与 `Drop { local }` 两个变体，`impl Drop for X` **已实现且真跑**（`target/api-audit/c01-drop-runs` exit 7、`c06-drop-insidelib` exit 9）。**订正（2026-12-01 晚）**：初稿此处写“工作区 `stdlib/packages/io/src/lib.ql` 已有 `impl Drop for File`”——那是一次未落地的尝试，已被还原，仓库今天没有它。**跨包 Drop glue 已于 2026-12-01 落地**（`60824e8c`：`.qi` 携带 `impl Drop`，消费侧生成本地转发析构；`target/drop-crosspkg/probe/verify` 的 `marker.txt` 由析构写出）。“有 `Drop` 的类型复制”诊断（`c03`）**已闭合**（2026-12-08 复核：`ql check` 即拒，`used after move` +「not copyable」note；`crates/ql-borrowck/src/analyze.rs` 的 `read_or_consume_operand`/`consume_droppable_place`；锁于 `tests/ui/drop_type_moved_twice`、`drop_semantics.rs`；题面里的 `drop(x)` 调用在 Qlang 不存在，名称解析即报 unresolved value）。依据对照：`docs/design/destructors.md` 第一节现状表与第九节的四步落地验收信号。所以规则 8 在**包内**早已可落地；**跨包**在 2026-12-01 晚也落地了（`60824e8c`）。**状态订正（2026-12-02 实测）**：`std.io` 自己也换过去了——`stdlib/packages/io/src/lib.ql` 的 `File` 是 `impl Drop` 的拥有者，写 10000 字节后不写 `close`、`ql run` exit 0、落地 10000 字节（`target/lead/probe/io-close`）。规则 9 的 `defer` 因此退成“要拿早期归还的关闭状态时才写”，不再是唯一的关闭手段（见本节规则 9 与 `docs/design/destructors.md` 第十节）。**订正（2026-12-01 晚）那句话不再成立**：它说初稿里“`stdlib/packages/io/src/lib.ql` 已有 `impl Drop for File`”是未落地的尝试、已被还原——那次尝试确实在 2026-12-01 被 `5d335d15` 还原过，但 2026-12-02 的 `c35b615c` 又把它落地了，仓库今天**有**它。
9. **过渡期的 `defer` 写法是唯一的手动形态**，且 `defer` 里只写自由函数。**状态订正（2026-12-01）**：旧版第一条边界“`defer <方法调用>` 触发编译器 ICE（E6）”**已修**——`target/api-audit/c04-defer-method` 的 `defer file.close()` exit 0，所以 `defer <方法调用>` 今天可用。剩下两条**已于 2026-12-02 复核后作废**：旧版说 `defer` 的参数里带 `String`（字面量或变量，同包跨包都一样）报 `LLVM IR backend foundation does not support cleanup lowering yet`（E26）——今天三种都可用（实测：`defer stamp2(path)`，`stamp2` 在依赖包、实参是 `String` 变量且函数体调 `std.io.write_file`，`ql run` exit 42 且清理真执行；`String` 字面量实参同样 exit 42）。`Int` 参数与 struct 参数（含跨包的 `File`）一直可用（E7）。尽管如此，本节仍建议过渡期写 `defer close_file(file)`：不是能力限制，而是 `std.io` 的公共面今天两个入口都在（`close_file` 与 `File.close` 同体），等析构落地后统一删替身即可，不必先把调用点改成方法再改回来。**不允许** `defer release_string(text)` 这类带 `String` 的清理——`free_string` 在过渡期只能在返回前手写。`close_file` 由 `std.io` 导出（`close_file(file: File) -> Int`；写作时在 `io/src/lib.ql:236`，**2026-12-02 起行号已变**：`close_file` 在 `io/src/lib.ql:282`、`FileHandle.close` 在 `:206`、`File.close` 在 `:229`），它**不是另一套关闭逻辑**：与 `File.close`、`File` 的析构同走私有 `release_record`（`io/src/lib.ql:680`）。**状态订正（2026-12-02 实测）**：`close_file` 没有随规则 8 落地而被删除——保留它有两个理由，一是 `defer close_file(file)` 这个写法，二是它**返回关闭状态**（析构不返回状态）。`defer file.close()` 也实测可用（`target/doc-io/probe/io-defer-close` exit 0）；`defer file.drop()` 不行，`drop` 被编译器直接拒（`the destructor `drop` cannot be called; it runs automatically when the value leaves scope`）。`defer` 的顺序是块内的逆序，与析构同向（`runtime-memory.md:36` **2026-12-02 订正**：析构顺序推导已实现，作用域退出先 `defer`（逆序）再析构（逆序）再 `StorageDead`，落点 `crates/ql-mir/src/lower.rs:2809-2835`）。
10. **跨包 `pub fn` 名字全局唯一**（临时，删除条件明确）。方法化完成之前，两个包不得导出同一个 `pub fn` 名字——**2026-12-05 实测：这条只对扁平导入成立**，别名限定调用（`use a as alpha` + `alpha.twice(10)`）在项目模式可用；这条规则的存在就是为了被删掉——它消失的条件是 `extend` 跨包可见（E2）或包限定调用落地（`standard-library.md` §6 第 4 条），任一成立即可删。**2026-12-02：E2 已接通**（跨包 `use <pkg>.<Type>.<method>` 到即可用），所以这条规则剩下的只是"改名清单还没清"这笔历史账，删规则的时机已经到了。它今天的具体代价见 §1.2 的 5 个临时改名额。
11. **`Option`/`Result` 的面只做方法，不做构造糖；泛型容器不进标准库**。`some`/`none_option`/`ok`/`err` 不需要存在——枚举变体本身就是构造（`Option.Some(v)`，`examples/starter/tests/smoke.ql` 已这么写）。泛型容器（`Vec[T]`、`ArrayList[T]`、`Map[K, V]`）不进标准库：`impl[T]` 的方法跨包解析不到、泛型体被复制进消费包后连 `malloc` 都解析不到（E14 实测），`extend [T; N]` 生成失败（E15 实测）；`std.array` 的 `Vec[T]` 与 `std.hashmap` 的 `MapIntInt` 作为**具体类型**保留，且**不再长第二个具体化实例**（不做 `MapStringInt`）。
    **订正（2026-12-07 实测，本分支）**：E14/E15 的结论只在「镜像里出现私有成员 / 体内直接解析被调包私有名」的形状下成立。`std.hashmap` 新增的 `HashMap[K, V]` 按下面的受限形状**跨包可用**（smoke 与 `ramdon_tests/executable_examples/170_hashmap_generic_symbol_table` 的 `ql run` exit 42 均实测）：(1) `impl[K, V] HashMap[K, V]` 里**只有 `pub` 成员**，没有私有辅助方法——消费包会重跑一份泛型体，未标注 `pub` 的名字解析不到；(2) 分配/释放走 `hashmap_alloc` / `hashmap_grow` / `hashmap_release` 三个**具体类型**的 pub 入口，体内不出现裸 `malloc`/私有 helper；(3) 无 trait bound，哈希/比较/释放由调用方以函数值传入（`hash_key: (K) -> Int`、`keys_equal`、`release_key`、`release_value`），K/V 必须是可复制且无析构的类型。因此规则 11 的「不进标准库」订正为：**在「全 pub 表面 + 具体分配入口 + 无私有成员」的约束下，泛型容器可以作为受限面进入标准库**；E14/E15 的直接教训是「私有成员与泛型体复制不能共存」，而不是「泛型一律不可用」。

### 2.1 五条“不许”

把“一件显然的写法”另一面写死，比写清“该怎么写”更能防止下一次扩张：

- 不许“每个动作再给一个 `_or` 变体”：`at` 与 `at_or` 并存时，调用者永远要先想“这里要不要 fallback”。要 fallback 的写法是 `arr.at(i).unwrap_or(d)`。
- 不许“每个动作再给一个 `_into(buffer)` 变体”：缓冲区的形态由调用者决定（`*mut U8` + `capacity`），不由库提供第二套。
- 不许“同名不同参数个数的重载当扩展手段”：方法今天不支持重载（`docs/design/builtin-methods.md` A.6），所以接口必须一开始就不靠重载；想扩展就换名字（`read` / `read_file` 是两个动作）。
- 不许“把 C 的返回值直接透出成公共 API”：`0/-1`、`-1` 哨兵、`*mut U8` 句柄都不出现在 `std.io` 的公共签名上；它们只能出现在 `extern "c"` 声明与包内的 `release`/`c_string` 这一层。
- 不许“`std.core` 再长出新函数”：`std.core` 的目标是 0 个自由函数（§1.3），它的位置是 `Int` 的 `extend` 块。

### 2.2 错误枚举约定（规则 5 的配套）

规则 5 把“能失败的动作”指向 `Result[T, E]`，剩下的问题全在 `E` 上。五条，每条都有 2026-12-01 的实测支撑：

1. **名字是 `<Domain>Error`，不是 `Error`。** 一个包只导出**一个**错误枚举，名字由它拥有的领域给出：`std.io` → `IoError`、`std.strconv` → `ParseError`、`std.hashmap` → `MapError`、`std.array` → `BoundsError`、`std.memory` → `AllocError`、`std.core` → `DivError`。**不许叫 `Error`**：两个包同时导出 `Error` 时 `ql run` 直接失败——
   ```text
   error: `ql run` found conflicting direct dependency public type imports for `Error`
   note: first package: `liba`
   note: conflicting package: `libb`
   hint: keep direct dependency public type names unique until package-qualified dependency type lowering lands
   ```
   （`target\errdoc\probes\errname`，exit 1）。**`use … as` 别名不救**（`target\errdoc\probes\dup`，同一条诊断）——判重发生在类型导入的扁平表上，与本地名无关（与 E20 的函数判重不同：函数的别名**能**绕开调用点，因为函数逐个导入、类型整包登记）。所以“一个包里 `Error`”这个最自然的名字恰恰是唯一不能用的名字，这是跨包组合的硬约束，不是口味。**这一节写作时是提案面**。**2026-12-02 实测**：`IoError`（`stdlib/packages/io/src/lib.ql:85`，10 个变体）、`ParseError`（`std.strconv`，5 个变体）、`MapError`（`std.hashmap`，1 个变体 `Grow`）、`CapacityError`（`std.string`，1 个变体 `TooSmall`）都已落地；`pub enum` 全库 **8** 个（上列四个 + `option`/`result` 各一 + `io` 的 `OpenMode`/`SeekFrom`）。**仍未落地**的是本规则给 `std.array` 的 `BoundsError`、`std.memory` 的 `AllocError` 与 `std.core` 的 `DivError`：这三个包今天没有错误枚举——`std.array` 的越界与 `std.core.div/rem` 都走 `Option`，`std.memory` 的 `alloc*` 回裸指针、不报错。
2. **粒度：一个操作一个变体，不带 errno 明细。** `IoError` 是 `{ Open, Read, Write, Seek, Close, Remove, Rename, CreateDir, RemoveDir, Alloc }`（写作时举的是前五个；2026-12-02 实测 `io/src/lib.ql:85-96`），不是 `{ NotFound, PermissionDenied, … }`：后者要一张 C `errno` 表，而 `errno` 在 MSVC 与 POSIX 上取值不同，这条路会把平台差异写进公共签名。变体名用**操作名**（`Read` 而不是 `IoFailure`），因为调用方唯一要决定的事是“哪一步没做成”。
3. **变体可以带负载，负载描述失败的输入，不描述错误码。** `Corrupt(Int)` 带引发失败的输入、`Short(Int)` 带差多少、`Rejected(Int)` 带被拒的值（`target\errdoc\worked\result` 三个变体全跑过）。载荷变体在 `match` 里必须**绑定**，不能写嵌套的枚举字面量模式（§2.4 第 2 条）。不带负载的变体写 `Missing`，**不写** `Missing()`。
4. **跨包不转换。** `?` 不做错误类型转换（`docs/design/syntax.md:1075` 记 `?` 对成功载荷做原值透传、对 `Err` 原样提前返回，不做 `E1 -> E2` 的转换；`docs/design/destructors.md` 同），所以组合的形态只有一种：**外层枚举用载荷变体包住内层枚举**，在 `match` 里搬一次。
   ```ql
   pub enum ParseError { Empty, Sign, Digit(Int), Overflow, BadRadix }   // 内层包（2026-12-02 实测：`std.strconv` 今天的就是这五个变体）
   pub enum LoadError { Parse(ParseError), Io }        // 外层包
   // 搬运点（`target\errdoc\probes\compose`，exit 3）：
   return match parsed {
       Result.Ok(inner) => Result.Ok(inner),
       Result.Err(reason) => Result.Err(LoadError.Parse(reason)),
   }
   ```
   **不推荐**把内层错误折成 `Int`（那是把 `E` 退回哨兵，规则 5 禁止的正是这个），也不定义 `Error` trait / 错误链（§5 非目标不变）。
5. **把错误变成进程退出码只有一个推荐位置：枚举上的 `impl` 方法**，例如 `impl LoadError { pub fn code(self) -> Int }`（`target\errdoc\probes\enummethod` 跨包 exit 42）。它属于“CLI 与测试驱动”那一层，**库内部不许调它**——库内部一旦按码分派，`E` 就又变成了数字。

### 2.3 迁移形状：四步，按“能先做什么”排

规则 5 的落地不是一次签名替换，因为它同时被两件还没实现的语言能力夹着（`?`、`Drop`）。四步，每步独立可回滚：

| 步 | 做什么 | 可回滚判据 | 前置 |
| --- | --- | --- | --- |
| 1 | **加 `Result` 主接口**（additive）：每包加 `pub enum <Domain>Error`，并把能失败的自由函数/方法换成 `Result`/`Option` 返回 | 旧名仍在，调用点不动即绿（§4.2 的两条命令） | 无。**今天可做** |
| 2 | **`?` 落地**（task-23，2026-12-01 起可用；MIR `2d711e9a`）：调用点从 `match` 收敛成一行 | `?` 不改变任何签名，只缩短调用点 | 已落地（§2.4 第 1 条）：同包/跨包都能传播并在失败路径跑完本帧 `defer`/析构；边界只剩“函数不可失败”“跨 fallible 枚举种类”“`defer` 里的 `?` 仍被后端拒”（`docs/design/syntax.md:1205`） |
| 3 | **删旧形态**：`_status` 临时名与 `(T, Bool)`、`-1` 哨兵从公共面消失 | 旧名删除后调用点必须全部改完，编译期即判据 | 第 1 步完成 |
| 4 | **`Drop`/`defer` 取代 `close`/`free`**：与规则 8/9 同一件事，错误模型不参与 | `close`/`free_string` 的调用点消失 | `impl Drop`（task-17） |

第 1 步里有一处**不是 additive**，必须单列：**`std.io.open` 只能直接换**。

一开始设想的写法是“新旧两个 `open` 并存，归并结束再删旧的”，实测不行（2026-12-01，`target\errdoc\probes\openover`）。包内重载本身合法（参数个数或类型不同），但两个同名 `pub fn` 一旦进跨包桥就撞符号：

```text
error: toolchain `<clang.exe>` failed with exit code 1: …/lib.1796071992413207200.codegen.ll:55:12: error: invalid redefinition of function `__ql_bridge_libp_open`
   55 | define i64 @__ql_bridge_libp_open({ ptr, i64 } %arg0, { i64 } %arg1) {
```

（`open(path: String) -> Int` 与 `open(path: String, mode: Mode) -> Int`，调用两个中任一个都报同一条错，exit 1；桥函数名不带参数特征。包内重载本身合法，所以这不是重载规则问题。）同理：**同参数不同返回类型的重载根本不存在**——`duplicate overload of `pick`: parameter types are the same `(Int)`; overloads must differ in parameter types or parameter count` + `ambiguous call to `pick``（`target\errdoc\probes\overret2` exit 1）。

所以：一个 `pub fn` 的**返回类型变化不能靠重载渡过**，而且即使靠参数个数区分也会把跨包桥打穿。“返回一个偷偷关着的 `File`”这个旧形态也没有任何保留价值（它正是规则 5 要废掉的那个东西），所以 `open` 与它的调用点（`stdlib/packages/io/tests/smoke.ql`、`examples/starter`）在**同一个提交**里换。

这也决定了其余包为什么能 additive：它们的新名字不同名，桥函数名不冲突（写作时举的例子是 `*_status`、`first` 对 `first_or`；**2026-12-02 实测**：`first`/`first_or` 两个都没落地，最终落地的是 `std.array.index_of -> Option[Int]` 与 `std.memory` 的删除）。

其余包第 1 步用的临时名是 **`<verb>_status`**：`_status` 描述的是**旧契约**（返回状态码），不描述类型，所以不违反规则 2 的“名字里不带类型”；删除条件随第 3 步。

**逐包表**（“现在”一列是 `stdlib/packages/*/src/lib.ql` 在 **2026-12-01** 的实测签名，是**写作时的失败形态**，只作迁移前对照；`4c350b21` 之后每一行都另标了 **2026-12-02 实测**——多数行的“第 1 步加什么”已经落地，所以那几列现在读作“今天的样子”。）：

| 包 | 现在（失败形态） | 第 1 步加什么 | 第 3 步删什么 | 备注 |
| --- | --- | --- | --- | --- |
| `std.io` | `open -> File`（失败=零句柄）、`read/write/seek/size/close -> Int`（`-1` 失败）、`read_file -> (String, Int)`、5 个路径函数 `-> Int`；**2026-12-02 实测**：这 6 个方法在 `FileHandle` 上（用 `file.handle` 取），`File` 自己只有 `close`/`view`，`open` 回 `File`——失败时 `file.handle.is_open()` 为 false（`target/doc-io/probe/io-failed-open` exit 42） | `open(path, OpenMode) -> Result[File, IoError]`；`File.read/write/seek/size -> Result[Int, IoError]`；`close(move self) -> Result[Int, IoError]`；`read_file -> Result[String, IoError]`；路径函数 `-> Result[Int, IoError]`（`exists -> Bool` 不动） | 零句柄 `File` + `is_open` 的失败报告；`lib.ql` 里 30 处 `0 - 1`（`Select-String '0 - 1'` 实测，HEAD 快照） | `is_open` **留作诊断**（“句柄现在开着吗”），不再承担失败报告；`free_string` 留到第 4 步 **再订正（实测于 2026-12-05）**：这 6 个方法今天直接挂在 `File` 上（`&self` 五个 + `close(move self)`），`file.handle` 与 `File.view` 已删；`file.is_open()` 是今天的失败报告写法。 |
| `std.memory` | 29 个函数，全是 `unsafe` 裸内存层；`alloc*` 失败=none 指针（**2026-12-04 实测**：今天 17 个函数、0 个方法（2026-12-06 复测）——`type_size` 已随语言的 `sizeof` 删除，`alloc`/`alloc_zeroed` 去掉了 `witness: *mut T` 参数；2026-12-02 时为 20 个；本行“第 3 步删什么”里列的 `at`/`get`/`set`/`fill`/`swap`/`zero_bytes`/`copy_bytes`/`move_bytes`/`realloc_typed` **九个已删**，”删 9 个“这条已经落地） | `alloc_bytes/alloc_zeroed_bytes/realloc_bytes -> Option[*mut U8]`；`Box.new -> Result[Box[T], AllocError]`；`release*` 不返回失败（`-> Void`/不返回） | **建议直接删 9 个**：`at`、`get`、`set`、`fill`、`swap`、`zero_bytes`、`copy_bytes`、`move_bytes`、`realloc_typed`——它们是“用裸指针手写 `memcpy`”，一旦有切片与 `Drop` 就没有理由是公共面（`type_size` 已在 2026-12-04 随 `sizeof` 落地删除，这条建议已全部执行完） | 它不属于错误模型的主战场：29 个函数里没有一个“能失败”，失败都在 `alloc` 的返回值上 |
| `std.string` | 22 个函数，可失败的只有 3 个：`byte_at -> Int`（`-1`）、`index_of -> Int`（`-1`）、`last_index_of -> Int`（`-1`）（**2026-12-04 实测**：今天 `std.string` 有 **2 个自由函数** `adopt` 与 `join`，其余 21 个已是 `extend String` 的方法；`byte_at`/`index_of`/`last_index_of` 都是 `Option[Int]`——本行“第 1 步加什么”已落地，“9 处 `0 - 1`”那组行号已失效） | `byte_at -> Option[Int]`、`index_of/last_index_of -> Option[String]`？——**否**：位置是 `Int`，`Option[Int]`；`split_into`（容量不足）`-> Result[Int, CapacityError]` | **8 处 `0 - 1`**（`Select-String '0 - 1'` 在 `string/src/lib.ql` 实测，2026-12-03 复核）：**6 处是哨兵**（`:94`、`:97` byte_at，`:182`、`:201` index_of，`:311`、`:320` last_index_of）、`order` 的 `:128`/`:136` 是**三路比较的结果**不是哨兵（不动）、`:582` 是 `split_into` 的容量不足（归 `CapacityError`，不是 `Option`）；行号均为 HEAD 快照实测，旧版这些地址全部偏移 | 其余 20 个不可失败（`slice` 越界**夹到范围内**，`standard-library.md:457-458` 已定），不进错误模型 |
| `std.strconv` | `parse_int/parse_int_radix -> (Int, Bool)`（**2026-12-02 实测：已落地**，两个都回 `Result[Int, ParseError]`，`ParseError` 是 5 个变体） | `parse_int -> Result[Int, ParseError]`，`ParseError { Empty, Sign, Digit(Int) }` | 两个 `(Int, Bool)`；`strconv/src/lib.ql:145` 一处 `0 - 1` | 本包在 TARGET 里并入 `std.string`（§3.7），所以它必须**先于**那次合并完成第 1/3 步，否则合并会把旧形态带进 `extend String` |
| `std.hashmap` | `map_insert -> Int`（0 新/1 覆盖/2 长不大）、`map_remove -> Int`（0 删/1 不在）、`map_get(…, fallback) -> Int`（**2026-12-02 实测：三者都已落地**——`map_insert -> Result[Bool, MapError]`、`map_remove -> Bool`、`map_get -> Option[Int]`（无 fallback），`map_slot_key`/`map_slot_value` 同样回 `Option[Int]`） | `insert(var self, key, value) -> Result[Bool, MapError]`（`Bool`=是否新键）、`remove(var self, key) -> Bool`、`get(self, key) -> Option[Int]`（**删 fallback**） | 三个 `Int` 状态、`free(move self)`（`impl MapIntInt` 的方法，第 4 步随析构消失）；和 3 处内部 `0 - 1`（`hashmap/src/lib.ql:333`、`:344`、`:354`，都是私有 helper 的“没找到”；HEAD 快照实测行号） | `map_valid` 的“结构已损坏”不是可恢复错误，是程序 bug：`MapError` **只有** `Grow` 一个变体，`map_valid` 的检查随字段私有化消失（§3.1 后果 2） |
| `std.core` | `div/rem -> (Int, Bool)`（**2026-12-02 实测：已落地**，两个都回 `Option[Int]`） | `div/rem -> Option[Int]` | `(Int, Bool)` 两处；另有 `core/src/lib.ql:36`、`:46` 两处 `return 0 - 1`（并入 `Option` 后消失） | 除数为 0 时**不存在商**，是“取不到值”那一支，不是“动作没做成”；§3.3 的 TARGET 面因此从 `(Int, Bool)` 改成 `Option[Int]` |
| `std.array` | `at -> Option[T]`（已是目标形态）、`first_or/last_or(…, fallback) -> T`、`index_of -> Int`（`-1`）、`vec_at_or(…, fallback)`（**2026-12-02 实测**：`first_or`/`last_or`/`vec_at_or` **三个都已删**，`index_of -> Option[Int]`；本行“第 1 步加什么”里的 `first`/`last` 从未落地） | `first/last -> Option[T]`、`index_of -> Option[Int]`、`Vec.at -> Option[T]`；`array/src/lib.ql:61` 是本包唯一一处 `0 - 1` | `_or` 三个、`-1` 一处 | `at` 已经对，是本规则唯一一个**在规则写成之前就写对**的函数 |
| `std.option` / `std.result` | 24 个函数，`unwrap`/`expect` 失败即 `exit` | 不改签名 | `-1` 没有；`map_ok/and_then_ok` 把 `E` 钉死 `Int` 的泛型桥限制（§3.7） | 它们是规则 5 的**模型本身**，不是迁移对象 |
| `std.test` | 6 个断言 `-> Int`（0 通过） | 不改 | 不改 | **规则 5 的唯一豁免**，理由见 §3.7 末：测试汇总协议见文首（2026-12-06 订正：`Never` 已落地）|

### 2.4 语言今天还表达不了的（逐条实测，错误模型需不需要它）

“需不需要”一列是这条缺口**是否挡住错误模型本身**，不是“它是否重要”：

| # | 缺口 | 实测诊断 | 错误模型需不需要它 |
| --- | --- | --- | --- |
| 1 | **`?` 早退（2026-12-01 起已真实传播）** | 旧诊断（写作时）：`let value: Int = load(41)?` → `local binding value has type mismatch: expected Int, found Result[Int, LoadError]`（`target\errdoc\probes\qres` exit 1）；`Option` 侧同（`target\lead\probe\optprobe`）。今天：MIR 把 `?` 降成成功/失败两条边（`2d711e9a`，成功边续走、失败边按 `return` 交回并跑完本帧 `defer`/析构；语句位 `if` 的分支尾临时值另有 `8aec9b99`），`ql check` 在 `crates/ql-typeck/src/typing.rs:2454` 的 `check_question` 校验可失败性；回归 `ramdon_tests/executable_examples/82_sync_question_mark_early_return_cleanup.ql`、`83_sync_result_question_mark_across_packages.ql`、`84_sync_generic_enum_question_mark_unit_error.ql`（各 exit 42）、`crates/ql-cli/tests/project_check_dependency_question_mark.rs`（3 passed） | **不再需要**：写法可以是 `match`（5–8 行）也可以是 `?`（1 行）。剩余边界只有三条：(a) 所在函数返回类型不可失败时拒（`type_question_mark_in_infallible_function`）；(b) 两个 fallible 枚举种类不同时拒（`type_question_mark_different_fallible_enum`）；(c) `?` 出现在 `defer` 里仍被后端拒（`docs/design/syntax.md:1205`）。 |
| 2 | 嵌套枚举模式（`Result.Err(LoadError.Missing) => …`，**2026-12-07 已支持**） | `LLVM IR backend foundation only supports binding, wildcard, literal, or tuple/tuple-struct/struct/fixed-array destructuring binding patterns`（`target\errdoc\probes\errresult` 首次） | 不再需要两层写法：嵌套载荷变体模式由 `nested_enum_payload_binds_only` 直接 lower（回归例 173）；`let` 位置与或模式 alternative 内的嵌套仍按 §2.2 的写法规约 |
| 3 | **`return` 不能当 `match` 分支的表达式** | `Result.Err(reason) => return Result.Err(LoadError.Parse(reason)),` → `expected expression`（`target\errdoc\probes\compose` 首次） | 需要（写法）：分支只能出**同类型的值**，所以提前返回要写在 `match` 之外 |
| 4 | **`Void` 作 `Result` 的 `T`**（**2026-12-04 已支持**） | `pub fn act(…) -> Result[Void, IoError]` 现在可声明、可构造 `Result.Ok(())`、可跨包导出；`Result[Void, Int]` 布局 `{ i64, [0 x i8] }`（实测 `target\lead10\probe-rv3` exit 7） | **已做**：`close`/`remove_file` 这类“只有失败没有值”的动作可以迁到 `Result[Void, E]`，不再回占位 `0`；`std.io` 已于 2026-12-04 迁移（`95d1e8db`：`remove_file`/`rename_file`/`create_dir`/`remove_dir` 回 `Result[Void, IoError]`，跨包再导出由 `dac58735` 的工程测试覆盖；`stdlib/packages/io/src/lib.ql:480/496/520/536`）。`Void` 作局部/参数/字段仍被拒（不是这一条的范围；`crates/ql-typeck/src/types.rs:1424-1443` 的 `same_valueless_value` 注释写明“a `Void` local or parameter stays rejected”）。 |
| 5 | **枚举值不能 `==`** | 当年：`LLVM IR backend foundation only supports integer, float, bool, or string equality comparisons`（`target\errdoc\probes\errops`）；**2026-12-04 起已可用**：enum 先比 tag 再比载荷，错误枚举可以与 `==` 比较（回归 `ramdon_tests/executable_examples/96_sync_aggregate_equality.ql`） | 不再需要（写法）：错误可以直接比较；仍然建议对「错误种类」用 `match`，因为比较只回答「是不是同一个」，拿不到载荷 |
| 6 | **`Result`/`Option` 的包必须在消费包自己的 `[dependencies]` 里**，即使签名里没点名 | 漏写 `std.result` → `LLVM IR backend foundation does not support return type std.result.Result[Int, Int] yet`（`target\errdoc\probes\nest` 首次 exit 1，加上依赖后 exit 42） | **需要**：这是诊断误导（说“不支持返回类型”，真因是包不在依赖图）；E11 那条结论就是它造成的假象 |
| 7 | **泛型 stdlib 函数的实参类型当场推不出来时失败**：`is_ok(Result.Ok(1))`、以及实参是**别的包**函数的返回值 | 「cannot synthesize direct dependency public function bridge for generic function」+ 点名 `is_ok`，附 「no call site binds the type parameter `T`: annotate the binding with the generic return type, or pass a value whose type mentions it」与 「generic function monomorphization is not implemented yet; use a non-generic wrapper with concrete parameter and return types」（`target\docs-generic\probe\fin\f7` exit 1、`probe\r4` exit 1）；先落成**带标注**的 `let` 再传则通过（`f8` exit 42） | 需要（写法）：**旧文本「每个 `is_ok`/`expect_ok` 的实参必须先落成 `let`」过宽** —— 实参是**本地**函数的返回值时不必先落 `let`（`f1`：`let ok_flag: Bool = is_ok(load(1))` exit 42，2026-12-02 实测），`expect_ok` 同理（`let code: Int = expect_ok(load(42), 1)` exit 42，`probe\e1`）。真正的要求是「实参表达式的类型当场可推」：`Result.Ok(...)` 字面构造、以及**别的包**函数的返回值，都要先经过一个带标注的 `let` |
| 8 | **`map_err` 改不了错误类型**：`Result[Int, LoadError]` 经 `(Int) -> LoadError` 映射 | 同第 7 条的泛型桥诊断；同类型 `(Int) -> Int` 通过（`target\errdoc\probes\errops` exit 42） | **不需要**：跨包组合用 `match` + 载荷变体（§2.2 第 4 条）已经够，`map_err` 的改类型形态不是必须 |
| 9 | **两个包各叫 `Error`** | `found conflicting direct dependency public type imports for Error`（`target\errdoc\probes\errname`） | **需要**：§2.2 第 1 条的全部理由 |
| 10 | **模块限定类型路径：`ql check` 放行，`ql run` 当成两个不同的类型**：`libp.LoadError`、`std.io.File` | `ql check` 回 `ok`；`ql run` 报 `local binding value has type mismatch: expected std.io.File, found File`（`target\errdoc\probes\gaptype`）、`call argument has type mismatch: expected std.io.File, found File`（`target\errdoc\probes\qualparam`）、`expected Result[Int, libp.LoadError], found Result[Int, LoadError]` + `path pattern has type mismatch: expected libp.LoadError, found LoadError`（`target\errdoc\probes\qualtype`） | 需要（写法）：**只能写导入后的短名**。这条比看上去更坏：`check` 绿、`run` 红，所以代码会在编译通过后才在链接前失败；task-19 只带调用侧，类型侧单独存在。**2026-12-02 重测，仍成立**（探针 `target/docs-fix/probe/qtype`：`use std.io` 之后写 `fn take(f: std.io.File)` + `var f: std.io.File = open(...)`，`ql check` 回 `ok` exit 0，`ql run` 报 `local binding value has type mismatch: expected `std.io.File`, found `File`` exit 1） |
| 11 | **`unwrap_ok`/`expect_ok` 的 `exit` 是私有 `extern`** | `unresolved value exit`；消费方自己声明 `extern "c" fn exit(code: Int)` 后通过（`target\errdoc\probes\errhelp` exit 42） | **不需要**：这是“没有 `Never`/trap”的临时代价（§3.7），`?` 与 `Never` 落地后这两个函数一并换形态。**2026-12-02 订正**：`?` 与 `Never` 都已落地（`stdlib/packages/option/src/lib.ql:8` 导出 `extern "c" pub fn exit(code: Int) -> Never`），`std.result` 仍把自己的 `extern "c" fn exit` 保持私有，原因**不再是**“没有 `Never`”，而是两个直接依赖不能导出同一个符号 `exit`（与 §2.2 第 1 条的类型判重同源）。 |
| 12 | **`impl Drop`**（task-17） | **已实现**（2026-12-01 订正；旧版记“未实现”）。`crates/ql-mir/src/scope.rs` 的 `CleanupKind` 有 `Defer`/`Drop` 两变体；`target/api-audit/c01-drop-runs` exit 7、`c06-drop-insidelib` exit 9（**订正 2026-12-02 实测**：2026-12-01 晚的订正写“`stdlib/packages/io` 里那次 `impl Drop for File` 尝试已还原，仓库没有它”——那是当时的实情（`5d335d15`），但 `c35b615c` 之后 `std.io` 的 `File` 就是 `impl Drop` 的拥有者，仓库今天**有**它，`target/lead/probe/io-close` 实测 exit 0、文件 10000 字节）。**跨包 Drop glue 当时仍缺**（2026-12-01 晚已由 `60824e8c` 补上，见 `docs/design/destructors.md`）（`c05-drop-crosspkg` exit 0、应为 9） | **不需要**：错误模型只管“失败怎么返回”，与“资源何时归还”正交；两者在同一份 `match` 里相遇，但不是同一个机制 |
| 13 | **内置类型上的方法跨包**（task-25） | `unknown member len on type String`（`docs/design/builtin-methods.md:214-224`） | **不需要**：`Result`/`Option` 的**自由函数**形态今天可用（`std.result` 就是自由函数），方法化是 API 形状问题，不是错误模型问题 |
| 14 | **泛型签名里的 `Result`**：`pub fn first[T, N](…) -> Result[T, Error]` | 可用（`target\errdoc\probes\gapgen` exit 42），但要求包内 `use std.array.len as len` 且调用点先绑定（第 7 条） | **不需要**新增能力；写法上有约束 |

### 2.5 两个可运行的样例：哨兵 vs `Result`

同一件事写两遍——读 `count=<十进制>`、加倍、写回，失败各有四种。两份都在 `target\errdoc\worked\`，都能跑：

| 目录 | 失败形态 | `ql run` | 文件结果 |
| --- | --- | --- | --- |
| `target\errdoc\worked\sentinel` | 每个失败一个 `Int`（1 读失败、2 没有 `=`、3 不是十进制、4 写失败、9 造输入失败），**成功值也是 `Int`** | **exit 42** | `target/ql/errdoc/out.txt` = `count=42` |
| `target\errdoc\worked\result` | `enum LoadError { Missing, Malformed, Rejected(Int) }`，`fn double_from(…) -> Result[Int, LoadError]`，`main` 用**两层 `match`** 折成退出码 | **exit 42** | `target/ql/errdoc/r/out.txt` = `count=42` |
| `target\errdoc\worked\result_fail` | 同源码，输入文件不存在 | **exit 1**（= `LoadError.Missing`） | 不写 |
| `target\errdoc\worked\result_variants` | 同 `double_from`，一次跑遍四个分支（缺失/格式/负数/正常） | **exit 42** | 4 个输出文件 |

两个样例差在哪，是这份迁移的全部论据：

- **调用点长度：`Result` 今天不会更短，反而更长。** `sentinel` 72 行（65 行非注释）、`result` 74 行（68 行非注释）——`Result` 侧多出的正是那几个两层 `match` 与 `if length < 0` 的替代品。`sentinel` 的 `double_from` 每个失败分支前要 `free_string` 两次，`result` 的对应函数保留同样的释放、只把 `return 1` 换成 `return Result.Err(…)`：**释放不是错误模型的成本，是`String` 没有析构（规则 8）的成本**，两版都得付。所以迁移在 `?` 落地之前**用行数换不到任何东西**，买到的是类型（下一行）。
- **可读性**：`sentinel` 的码表只存在于注释里（“1 读失败、2 没有 `=`…”），成功返回 `4` 时它和“第 4 种失败”无法区分——这不是写法差，**是表示力差**：`Int` 同时承载值域与错误域。
- **代价**：`result` 侧今天必须写两层 `match`（§2.4 第 2 条）、必须先把 `read_file` 的返回值拆开（写作时是 `let (text, length) = read` 的元组；**2026-12-02 实测**：`read_file` 今天是 `Result[String, IoError]`），且 `Result` 在 `main` 里没有 `?` 就仍然要 6 行。**迁移买到的不是“短”，是“失败与成功永不可混淆，且失败带得出是哪一种”。**
- **三份实测共用的脚手架坑**：`create_dir("target/ql/errdoc/r")` **不建中间目录**（`standard-library.md:490` 已记），父目录要先建，否则 `seed` 那一层失败、程序 exit 9（写作时的形态是返回 `-1`；**2026-12-02 实测**：`create_dir` 今天是 `Result[Int, IoError]`，“不建中间目录”这条仍在）——第一次跑 `result` 就栽在这里（`target\errdoc\worked\result` 首轮 exit 9）。

## 3. 目标面

两层：**NOW** 是今天能编译能跑的约束下的脸，**TARGET** 是规则 8/10 落地后的脸。两层的名字与语义一致，只有形态变，这样迁移是“同一份 API 两次落地”，不是两次设计。

### 3.1 `std.io`：`File` 的生命周期（核心）

写作时（2026-12-01）：11 个自由函数，每个都以 `path: String` 开头，每次调用都 `fopen`+`fclose`（另有 6 个方法，见下）。**2026-12-02 起这句已不成立**：`open` 回一个 `File` 拥有者、关闭由析构负责，读写落在 `file.handle` 上的 6 个方法（见第十节）。写一个文件要 `write_file(path, contents)`；写三块要三次 `fopen`。**没有任何地方能表达“这个文件现在开着”**，因此也没有任何地方能表达“它什么时候关”。

**订正（2026-12-02，实测于 2026-12-02）**：本节前版这段写“忘 `close` 的代价…写 10000 字节后**不关**、在同一进程里读回只有 **8192** 字节”——**这句话今天不成立，忘 `close` 也不丢数据**。实测：`target/lead/probe/io-close` 用 `file.handle.write` 写 10000 字节、**全程不写一次 `close`**，`ql run` exit 0，落地文件正好 10000 字节。写作时那句话是对的：那时代码里根本没有 `impl Drop`，缓冲只有人 `fclose` 时才刷。**它才是本节把“归还”当成头等问题的实证，而现在那个问题已经被回答**——所以保留它作为“当初为什么要做这件事”的记录，只去掉“今天仍是这样”。顺带一条同类实测（2026-12-02）：`File` 今天不可复制，`let second: File = first` 之后再用 `first.handle` 报 `local `first` was used after move`（`target/doc-io/probe/io-copy2`，`ql run` exit 1），所以前版担心的“两个绑定各自 `close`”在类型层面已经不可能。

**NOW（写作时的可编译面，E8/E7/E23 实测；2026-12-01 又按 `stdlib/packages/io/src/lib.ql` 校一遍）**——**2026-12-02 订正：形状过时，别再照它写代码**。今天的 `pub struct File { record: *mut U8 }` 就是 `FileHandle`；`File` 是 `pub struct File { pub handle: FileHandle }` + `impl Drop`，六个方法挂在 `FileHandle` 上，`File` 只留 `close(move self)` 与 `view(var self) -> FileHandle`。签名与返回值没变，接收者从 `File` 换成了 `file.handle`；本节末尾给了今天的真实面。
**再订正（实测于 2026-12-05）**：`FileHandle` 与 `view` 已被删掉，形如 `file.handle.read(...)` 的写法今天编译不过——六个动作就是 `File` 的方法（`file.read(...)`），`&self` 接收者不需要 `var` 绑定、也不消耗绑定。

```ql
package std.io

pub enum OpenMode { Read, Write, Append }      // 已在（`io/src/lib.ql:69`）
pub enum SeekFrom { Start, Current, End }     // 已在（`:76`）

pub struct File {
    record: *mut U8,      // 共享 record：两个绑定复制后同时 close 也不会双重 fclose（`:82-84`）
}

impl File {
    /// 句柄有效即开着。构造失败时 handle 为零，这个属性就是失败报告（规则 4/5）。
    pub fn is_open(self) -> Bool
    /// 最多读 capacity 字节进 buffer，返回读到的字节数（`-1` 失败）。
    pub fn read(self, buffer: *mut U8, capacity: Int) -> Int
    /// 写一个 String，返回写入字节数（`-1` 失败）。
    pub fn write(self, contents: String) -> Int
    /// fseek，返回新偏移（`-1` 失败）。
    pub fn seek(self, offset: Int, from: SeekFrom) -> Int
    /// fseek+ftell 得到字节长度，位置复原（`-1` 失败）。
    pub fn size(self) -> Int
    /// 归还句柄（`move self`）。显式形态，今天必须有人调它。
    pub fn close(move self) -> Int
}

/// 构造：唯一入口（规则 4）。下一代：`open(path, OpenMode) -> Result[File, IoError]`（§2.3、§2.5）。
pub fn open(path: String, mode: OpenMode) -> File

/// 过渡替身（规则 9）：`defer close_file(f)` 是今天最稳的自动归还写法。
/// **注**：`defer f.close()` 的编译器 ICE（E6）已在 2026-12-01 修好
/// （`target/api-audit/c04-defer-method` exit 0），所以这里不再是能力限制，
/// 只剩“统一到析构落地后一次删替身”的迁移便利。
pub fn close_file(file: File) -> Int

/// 两个整文件动作（规则 3：它们是别的动作，不是 write/read 的变体）。
/// `read_file` 回 `Result[String, IoError]`（**2026-12-02 实测**，`io/src/lib.ql:345`）；`String` 由本包分配，调用者负责还。写作时是 `(String, Int)` 元组（旧引 `:266`）。
/// **`std.io` 里没有 `read_all`**（旧版此处误写）：**2026-12-02 实测**，`std.input` 有 `read_all() -> Option[String]`。
pub fn write_file(path: String, contents: String) -> Int
pub fn read_file(path: String) -> Result[String, IoError]   // 2026-12-02 实测

/// 路径与目录（规则 1 的 (b)：没有接收者）。
pub fn exists(path: String) -> Bool
pub fn remove_file(path: String) -> Int
pub fn rename_file(from: String, to: String) -> Int
pub fn create_dir(path: String) -> Int
pub fn remove_dir(path: String) -> Int
pub fn join_path(parent: String, child: String) -> String
```

**NOW 面里刻意没有的东西**，每一条都是实测逼出来的，不是取舍：没有 `bytes_written()`（旧理由 E4/E25，**2026-12-06 已被探针证伪**，见文首；本轮不改调用点，留待 S4）；没有 `open_or(...)`（规则 4 的“不许第三种”）。**注**：旧版此处还列了“没有 `File.close(move self)`”，与本节上一段列的 `pub fn close(move self) -> Int`（`io/src/lib.ql:185`）自相矛盾——**`close(move self)` 是有的**，它就在 6 个 `File` 方法里；写作时 `move self` 的机制只是移动检查、不带来归还，所以它叫“显式形态”。**2026-12-02 订正**：`close(move self)` 今天在 `File` 与 `FileHandle` 上都有，而且它**带来归还**（走私有 `release_record`，与析构同一个体）；“显式形态”对今天的代码不再准确——显式只剩“要拿关闭状态”的意思，不是“要归还”。
**再订正（实测于 2026-12-05）**：`close(move self)` 今天只在 `File` 上（`FileHandle` 已删），仍然**带来归还**（走私有 `release_record`，与析构同一体），且调用后原绑定失效。

使用侧，写作时的手动形态（E23 实测跑通，`target\\docs-api-probe4` 的 `iodemo` 包 + `app` 消费包）。**2026-12-02 订正**：这段代码今天编译不过（`input.is_open()`/`input.read(...)` 要写成 `input.handle.is_open()`/`input.handle.read(...)`），而且 `defer close_file(input)` 已非必需——析构会关。保留作对照：
**再订正（实测于 2026-12-05）**：这段代码今天编译得过——`input.is_open()` / `input.read(...)` 又是正确写法（`FileHandle` 与 `.handle` 已删）；`defer close_file(input)` 依然可用且依然不必需（析构会关）。

```ql
fn copy(src: String, dst: String) -> Int {
    let input = open(src, "rb")
    if !input.is_open() { return 1 }
    defer close_file(input)                    // 规则 9：今天唯一可用的自动归还
    var buffer: [U8; 4096] = [0; 4096]    // 实际写法见 io 冒烟测试，长度 32 更短
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = input.read(block, 4096)
    let output = open(dst, "wb")
    if !output.is_open() { return 2 }
    defer close_file(output)
    let written = output.write("…")
    return 0
}
```

**TARGET（规则 8 落地后）**

```ql
package std.io

pub struct File {
    handle: *mut U8,      // 私有字段由约定而非语言保证（E10：跨包字段可读、可字面量构造）
}

impl File {
    pub fn is_open(self) -> Bool
    pub fn read(var self, buffer: *mut U8, capacity: Int) -> Int
    pub fn write(var self, contents: String) -> Int
    pub fn seek(var self, offset: Int, from: Seek) -> Int
    pub fn size(self) -> Int
    /// 提前归还。消耗值，之后再用是 `used after move`（E13）。
    /// 这是“不要等到作用域结束”的唯一写法。
    pub fn close(move self) -> Int
}

/// 失败即不返回，且告诉呼唤者哪一步没做成（规则 5）。
/// 跨包 `Result` + 包定义枚举今天可用（`target\errdoc\probes\ioresult` exit 42），
/// 所以这一行的前置只有 §2.3 第 1 步的“同提交换 open”。
pub fn open(path: String, mode: OpenMode) -> Result[File, IoError]

pub fn read_file(path: String) -> Result[String, IoError]   // 2026-12-02 实测
pub fn write_file(path: String, contents: String) -> Int
pub fn exists(path: String) -> Bool
pub fn remove_file(path: String) -> Int
pub fn rename_file(from: String, to: String) -> Int
pub fn create_dir(path: String) -> Int
pub fn remove_dir(path: String) -> Int
pub fn join_path(parent: String, child: String) -> String
```

目标面的调用点（`close_file`、`close` 都不出现）：

```ql
fn copy(src: String, dst: String) -> Int {
    let input = open(src, OpenMode.read)
    let output = open(dst, OpenMode.write)
    var buffer: [U8; 4096] = [0; 4096]
    let block: *mut U8 = unsafe { (&buffer) as *mut U8 }
    let taken = input.read(block, 4096)
    let written = output.write("…")
    return 0
}
// 两个 File 在函数返回时归还；没有任何显式 close。
```

三个数字说明这件事值多少：`std.io` 的公共面从 **11 个自由函数 + 6 个 `File` 方法**降到 **6 个 `FileHandle` 方法 + `File` 的 `close`/`view` + 1 个 `open` + 6 个路径函数 + 2 个整文件糖**（**2026-12-02 实测**：自由函数 12 个——`open`/`close_handle`/`close_file`/`write_file`/`read_file`/`exists`/`remove_file`/`rename_file`/`create_dir`/`remove_dir`/`join_path`/`free_string`；`FileHandle` 6 个方法、`File` 2 个）；`free_string` **保留**（`String` 是规则 8 的唯一豁免，见 §2 规则 8）；`write_file`/`read_file` 两个“每次重新 `fopen`”的入口收进 `File`（`write_file`/`read_file` 保留为整文件糖，`close_file` 随析构删除）。`close_file` **没删**：它今天与 `close_handle` 一起留在公共面上（2026-12-02 实测 `io/src/lib.ql:314`/`:322`），所以“降到”那半句是写作时的预测。**注**：旧版此处写“13 个自由函数降到 5 个 `File` 方法（NOW 也是 5 个；seek 在 TARGET 才出现）”，两处都不对——NOW 就是 6 个方法（含 `seek`，`io/src/lib.ql:138`），自由函数是 11 个；另旧版列举的 `append_file`/`create_file`/`file_size`/`read_all` **在 HEAD 里一个都不存在**（`Select-String` 0 命中），它们是更早一代的面，不该再当“今天要收敛的入口”。
**再订正（实测于 2026-12-05）**：上句里“降到 **6 个 `FileHandle` 方法 + `File` 的 `close`/`view`**”是 2026-12-02 的预测落地形状；`&self` 落地后落点改成一个类型 —— 六个方法（五个 `&self` + `close(move self)`）**都在 `File` 上**，`FileHandle` / `view` 已删，公共面是 **11 个自由函数 + 6 个方法 = 17 个 `pub fn`**（`close_handle` 没了，`close_file` 保留）。收敛方向没变，只是收敛到的类型从两个变回一个。

**今天的真实面（2026-12-02 实测，`c35b615c`）**
> **2026-12-05 订正：本节以下“今天的真实面”是 2026-12-02 的面，已不是今天的面。** 今天形状见 §3.1 末尾的“2026-12-05 的真实面”，以及 `stdlib/packages/io/src/lib.ql`：`FileHandle` / `File.view` / `close_handle` 已删，六个方法在 `File` 上。下面三小节保留作那一版落地形状的记录。

上面 `NOW` / `TARGET` 两块都停在“六个方法挂在 `File` 上”这个形状；落地时它被拆成了两个类型。当时记下的理由是**没有 `&self`**（`move self` 是一次移动、`var self` 也仍是“拿走”），但那个观察的根因是**依赖桥把接收者渲染成了按值 FFI 参数**，`8fcf263a` 已改掉（`var self` / `self` 今天按引用过桥，`file.view()` 不再消费 owner）。`&self` 在 2026-12-05 落地后这条理由彻底不成立（`&self` 只读、按 place 传、调用点不要求可写 place）。拆分仍然留着，但真正的理由换成**类型分工**：`FileHandle` 是**可复制的视图**，能从 `File` 里复制出来、比 owner 活得久、也能作为依赖桥的转发签名独立传递；`File` 只留“谁负责关”。于是：
**再订正（实测于 2026-12-05）**：`&self` 落地后“类型分工”这个理由也消失了——没有 `&self` 时需要一个不消耗 owner 的接收面，有了 `&self` 之后同一个 `File` 就能既当 owner 又当调用面。`FileHandle` / `File.view` / `close_handle` 已删（task-113）。

```ql
pub struct FileHandle { record: *mut U8 }          // 可复制，没有 Drop：六个方法挂这里
pub struct File { pub handle: FileHandle }          // 拥有者：impl Drop，不可复制
```

- `FileHandle`：`is_open(self) -> Bool`、`read(self, buffer, capacity) -> Result[Int, IoError]`、`write(self, contents) -> Result[Int, IoError]`、`seek(self, offset, from) -> Result[Int, IoError]`、`size(self) -> Result[Int, IoError]`、`close(move self) -> Result[Int, IoError]`，用 `file.handle` 取（**2026-12-02 实测**：五个动作全部回 `Result`，不是裸 `Int`；`stdlib/packages/io/src/lib.ql:147-245`）。
- `File`：`close(move self) -> Result[Int, IoError]`、`view(var self) -> FileHandle`（**2026-12-02 实测**：`close` 今天回 `Result`），外加 `impl Drop for File` 的 `drop(move self) -> Void`。`view` 与 `file.handle` 今天都能用（2026-12-02 实测，见 §本节前文与 `docs/design/destructors.md` 第十节）：`var file` → `let seen = file.view()` → `seen.write` 写 10 字节 → `file.handle.is_open()` 仍为 true → `file.close()` 回 0，exit 42。旧版这里写“`view` 今天不要调用（`var self` 接收者仍会消费 owner）”，已被 `8fcf263a` 修掉。取视图仍推荐 `file.handle`（少一次调用）。
- 两条关闭路（析构、显式 `close`/`close_file`/`close_handle`）走同一个私有 `release_record`，它进体先 `record_claim` 清 open flag——谁先到谁 `fclose`，后到的直接返回成功（`target/doc-io/probe/io-double-close` 两次 `close_handle` 都 exit 0）。
- record **故意不 `free`**：`FileHandle` 可以从 `File` 里复制出来、比 owner 活得久，提前释放会让还活着的 `is_open()` 读已释放内存。代价是每次 `open` 漏 16 字节，这是记录在案的取舍（[destructors.md 第十节](destructors.md) 有完整论证）。
- 与 `TARGET` 的差别（**2026-12-02 实测**）：`Result[File, IoError]` 与 `IoError` **今天都已经存在**（`open -> Result[File, IoError]`、`IoError` 10 个变体），写作时这句“还不存在”已过期。真正与 `TARGET` 不同的是形状：`TARGET` 把 `read`/`write`/`seek` 写成 `read(var self, …)` 的“就地改偏移”，落地时它们挂到了 `FileHandle` 上、接收者是 `self`（不写回 owner），`File` 只剩“谁负责关”。
**再订正（实测于 2026-12-05）**：与 `TARGET` 剩下的差别只有一条——`read` / `write` / `seek` / `size` 的接收者是 `&self`（调用点不需要 `var` 绑定、不写回 owner），`close` 是 `move self`；`FileHandle` 那层已删。

今天的调用点（`target/lead/probe/io-close` 的原文，实测 `ql run` exit 0、落地 10000 字节）：

```ql
fn stage() -> Int {
    let chunk: String = repeat("abcde", 2000)
    let file: File = open("target/lead/io-close.txt", OpenMode.Write)
    let wrote: Int = file.handle.write(chunk)      // 六个动作都在 handle 上
    let freed: Int = free_string(chunk)
    return wrote}                                  // 不写 close：file 出作用域时析构关
```

**2026-12-05 的真实面（实测于 2026-12-05，HEAD `3691928e` 之后）**

上面的 `FileHandle` / `file.handle` / `view` 面是 2026-12-02 的落地形状，今天已经收成一个类型（task-113）。`&self` 在 2026-12-05 落地后，原来逼出“可复制视图”的那个理由（“没有不消耗 owner 的接收者”）不存在了，于是六个方法直接长在 `File` 上：

```ql
pub struct File { record: *mut U8 }                              // 拥有者：impl Drop，不可复制
impl Drop for File { fn drop(move self) -> Void }                // 作用域出口关文件
impl File {
    pub fn is_open(&self) -> Bool
    pub fn read(&self, buffer: *mut U8, capacity: Int) -> Result[Int, IoError]
    pub fn write(&self, contents: String) -> Result[Int, IoError]
    pub fn seek(&self, offset: Int, from: SeekFrom) -> Result[Int, IoError]
    pub fn size(&self) -> Result[Int, IoError]
    pub fn close(move self) -> Result[Int, IoError]
}
```

`File.view`、`FileHandle` 与 `close_handle` 已删；`close_file(file: File)` 保留（`defer close_file(file)` 仍是文档里的形状）。五个 `&self` 方法按 place 传、只读 `self` 字段，**调用点不需要 `var` 绑定**（`let file: File = open(path, OpenMode.Write)?; file.write(chunk)` 可用），也不消耗绑定；`close` 是 `move self`，调用后原绑定失效。上面那段调用点今天写作 `file.write(chunk)`（不是 `file.handle.write(chunk)`）。`std.io` 今天是 `lib.ql` 668 行、`tests/smoke.ql` 的 case 数不变而逐个入口仍断言过；`pub fn` 计数 17 = 11 自由 + 6 方法（实测于 2026-12-05）。

**2026-12-08 追加：只读句柄的 flush 契约（`f0188a82`）。** 运行时 ABI `qlrt_io_flush` 对**读模式句柄**返回 `0` = `Ok(())`，即“没有可刷新的缓冲”按成功的空操作处理，不再当成写入失败；两个后端各一条 `if file.mode == MODE_READ { return 0; }`（`crates/ql-runtime/src/fiber/io.rs` 的 IOCP `flush` 与 `sync_backend::flush`），对应回归 `read_only_flush_is_a_noop`、`sync_backend_read_only_flush_is_a_noop`。QL 侧今天唯一暴露的 `flush` 在异步面：`AsyncFile.flush(&self) -> Result[Void, IoError]`（`stdlib/packages/io/src/lib.ql:1113` 的 `pub struct AsyncFile`、`:1195` 的方法；2026-12-08 复核，`File` 没有 `flush` 方法）。跨平台口径一致：IOCP 与同步两个后端都对只读句柄短路（`f0188a82` 的 diff 各自加了同一守卫）。**注意归属**：`f0188a82` 在 main `df7a7fa9` 上，**本节所在的 base `bf28e6b9` 尚无此提交**——base 上只读句柄的 flush 仍按写入路径处理（未实测其失败形状，代码在 `crates/ql-runtime/src/fiber/io.rs` 的 `flush`）。

**2026-12-08 收尾口径（本轮 unixapi 审计）。** `std.io.File` 的默认写法是**不写 `close`**：`impl Drop for File` 在作用域出口走 `release_record`（`fclose`，先刷用户态缓冲再关句柄），内容落盘不依赖调用点。证据是两条新回归：`ramdon_tests/executable_examples/188_file_scope_drop_flush`（写 10000 字节、不 `close`、函数返回后重新 `read_file` 读回 10000——10000 不是 4096 的整数倍，还留在 CRT 写缓冲里的 1808 字节只有 `fclose` 会刷出去）与 `189_file_drop_releases_handle`（析构后立刻 `remove_file` 同一路径必须成功；Windows 上未 `fclose` 的句柄会让 `_wremove` 拿共享冲突，所以这是“句柄真的关了”的判别；POSIX 上删除打开中的文件本来就成功，没有判别力）。**显式 `close` 只留三种场合**：①要提前释放（同一路径马上要重开读、收尾要删文件、长作用域里尽早放手）；②需要 `close(move self) -> Result[Int, IoError]` 的**关闭状态**（析构丢弃状态，所以 `write_file` 才在实现里显式收尾）；③过渡期的 `defer file.close()`。`ramdon_tests/executable_examples/` 今天剩 5 处显式 `close`（`159_file_io_fiber_threshold` 两处、`160_file_io_threshold_edges` 三处），逐条都是①或②，已就地加注释；唯一可省的一处（159 的读句柄）已改成作用域自动关闭。同层结论：`out.Line` 有 `Drop`（释放记录与缓冲；`finish` 交出的 `String` 仍按 `String` 豁免由 `free_string` 释放）；`fs` 没有句柄类型（每次调用自己 `fopen`/`fclose`）；`memory.Box[T]` 仍是手动 `box_free`（泛型 `Drop` 未落地，见 `stdlib/packages/memory/src/lib.ql` 的注释）——后两者都不产生“必须记得 close”的调用点。标准库侧再钉一条同契约回归（2026-12-09）：`stdlib/packages/io/tests/scope_drop.ql` 由 `ql test stdlib` 直接跑——写 10000 字节后不 `close` 就离开作用域，`read_file` 必须逐字节读回 10000（含 4095/4096 缓冲边界）；写句柄按值移进被调函数、被调作用域结束后同一路径必须能重开并 `remove_file`（Windows 上未 `fclose` 的句柄会让删除失败，重复 `fclose` 是 UB，所以删除成功即单次关闭的判别）。


**生命周期设计的三条硬性后果**，写在实现之前要想清楚：

1. **值语义会让 `File` 被复制**。今天 `let b = a` 对聚合值隐式复制（`runtime-memory.md:23`），实测 `File` 复制后两个绑定各自 `close` 都成功（E1 之后依据构造出的第二个探针，`target\docs-api-probe4` 的 `copy2.txt`；同一句柄被 `fclose` 两次是未定义行为）。所以析构方案必须让**持有资源的类型默认不可隐式复制**（线性类型或“有析构即不 Copy”），否则规则 8 一上线就是双重释放。这条是 `docs/design/destructors.md` 的**前置条件**，本文只标出它。**2026-12-02 订正：这条前置条件已满足**——`let second: File = first` 之后再用 `first.handle` 报 `local `first` was used after move`（note：`consumed here because the type has a `Drop` implementation and is not copyable`，`target/doc-io/probe/io-copy2` exit 1），`File` 已不可复制；同一份 record 上重复 `close` 也不再是双重 `fclose`（`target/doc-io/probe/io-double-close` 两次都 exit 0）。
2. **封装不是语言保证，而且今天无法表达**。`pub struct` 的字段跨包可读、可字面量构造（E10），**`pub` 写在字段上是语法错误**（`expected field name`，E10 补测），所以没有任何写法能把 `File.handle` 标成私有：`impl File` 的 `read`/`write` 可以保证“只能通过方法用”，但不能阻止调用方直接 `File { handle: some_pointer }` 伪造一个。语言层要补的是“结构体字段默认私有 + `pub` 字段”，这是 `File` 面成立的第 2 个前置条件（第 1 个是线性类型）。`std.memory` 的 `Box[T] { pointer }` 与 `MapIntInt { state }` 同病。
**再订正（实测于 2026-12-05）**：`File` 今天只有一个字段 `record: *mut U8`，没有 `handle` 字段可伪造；封装仍然不是语言保证（字段跨包可读、可字面量构造），但伪造的入口从 `File { handle: ptr }` 变成了 `File { record: ptr }`。
3. ~~**`defer` 今天不能写方法调用**~~（E6，ICE 在 `renderer.rs:8650`）——**2026-12-01 订正：已修**，`target/api-audit/c04-defer-method` 的 `defer file.close()` exit 0。它曾是编译器缺陷而非设计选择，卡在“自动归还”的过渡形态上；今天这条不再构成任何阻塞（剩下的真阻塞是跨包 Drop glue，c05）。

### 3.2 `std.memory`：从 29 个函数到 4 个原语 + 方法组

今天 `std.memory` 的 29 个函数里，**25 个的第一参数是被操作的那个东西**（§1.3 的 `(a)` 列；订正：旧句写 21，与同表 `(a)` 的 25 自相矛盾，21 是更早一代 25 个函数时的残留数）。它是“本该是方法”最纯的一例。

**NOW**

```ql
package std.memory

pub struct Block { address: *mut U8, size: Int }
pub struct Box[T] { pointer: *mut T }

/// 分配器原语：无类型，4 个（规则 1 的 (b)：没有“被操作的值”）。
pub fn alloc_bytes(bytes: Int) -> *mut U8
pub fn alloc_zeroed_bytes(count: Int, bytes: Int) -> *mut U8
pub fn realloc_bytes(block: *mut U8, bytes: Int) -> *mut U8
pub fn release_bytes(block: *mut U8) -> Int

/// 名义类型上的方法：跨包可用（E1），今天就能落地。
impl Block {
    pub fn address(self) -> *mut U8
    pub fn size(self) -> Int
    pub fn is_empty(self) -> Bool
    pub fn release(self) -> Int          // 目标：析构代替（规则 8）
}

impl[T] Box[T] {
    pub fn new(value: T) -> Box[T]      // 目标形态；今天关联调用生成失败（E9），见下
    pub fn get(self) -> T
    pub fn set(var self, value: T) -> Int
    pub fn pointer(self) -> *mut T
    pub fn release(self) -> Int          // 目标：析构代替
}

/// 指针上的方法：机制可用（E17），跨包 `extend` 也已接通（E2 已修，2026-12-02），今天仍是自由函数只是因为包内还没写 `extend *mut T` 块。
pub fn read[T](pointer: *mut T) -> T
pub fn write[T](pointer: *mut T, value: T) -> Int
pub fn get[T](pointer: *mut T, index: Int) -> T   // 2026-12-02 实测：已删（连同 set/fill/swap/at/realloc_typed）
pub fn set[T](pointer: *mut T, index: Int, value: T) -> Int
pub fn fill[T](pointer: *mut T, count: Int, value: T) -> Int
pub fn swap[T](left: *mut T, right: *mut T) -> Int
pub fn at[T](pointer: *mut T, index: Int) -> *mut T   // 今天就叫 at（`memory/src/lib.ql:179`）；与 std.array.at 冲突（§1.2）。**§4 第 4 步的临时改名 `element_at` 从未落地**（`Select-String 'element_at'` 0 命中），它是提案，不是现状；方法化后一并消失
// `type_size[T](witness: *mut T)` 已删：语言现在有 `sizeof(T)`（实测于 2026-12-04）
pub fn alloc[T](count: Int) -> *mut T
pub fn alloc_zeroed[T](count: Int) -> *mut T
pub fn realloc_typed[T](pointer: *mut T, count: Int) -> *mut T
pub fn release[T](pointer: *mut T) -> Int
```

**TARGET**

```ql
package std.memory

pub struct Box[T] { pointer: *mut T }     // 作用域结束即 free

impl[T] Box[T] {
    pub fn new(value: T) -> Box[T]
    pub fn get(self) -> T
    pub fn set(var self, value: T) -> Int
    pub fn release(move self) -> T          // 提前归还并取回值
}

/// 指针方法：`extend` 跨包已可见（E2 订正，2026-12-02），14 个自由函数可以变 10 个方法；`extend[T] *mut T` 的泛型接收者仍生成失败（E15）。
extend[T] *mut T {
    pub fn read(self) -> T
    pub fn write(self, value: T) -> Int
    pub fn at(self, index: Int) -> *mut T
    pub fn get(self, index: Int) -> T
    pub fn set(self, index: Int, value: T) -> Int
    pub fn fill(self, count: Int, value: T) -> Int
    pub fn swap(self, other: *mut T) -> Int
    pub fn release(self) -> Int
}

/// 只剩 4 个无类型分配原语 + 3 个字节搬运（`*mut U8` 方法）。
pub fn alloc_bytes(bytes: Int) -> *mut U8
pub fn alloc_zeroed_bytes(count: Int, bytes: Int) -> *mut U8
pub fn realloc_bytes(block: *mut U8, bytes: Int) -> *mut U8
pub fn release_bytes(block: *mut U8) -> Int
```

注意一条已实测的实现约束（E18）：`free` 返回 `Void`，写成 `let freed = free(block)` 会生成 `store void void` 并被 clang 拒。包内必须有一个 `release_bytes`/`release` 这样的 `-> Int` 包装（`std.io` 的私有 `release` 就是同一个原因，注释 `:33-35`）。这是**实现细节**，不进公共面。

**2026-12-07 落地的过渡契约：`Box[T]` 用「借地址」而不是值返回**（不改编译器 ABI / `.qi` schema，只改 stdlib 面）

`box_get` 原先 `-> T` 值返回，与搬出/释放入口同时存在时会产生**两个所有者**（dropprobe p03：`let copied = box_get(boxed)` 之后 `boxed` 与 `copied` 各自析构一次，载荷的 `Drop` 跑两遍）；`box_set` 原先直接写穿槽位、旧载荷从不析构（p04：覆盖即泄漏）。今天的实现：

```ql
pub fn box_get[T](boxed: Box[T]) -> *mut T     // 只借，不交所有权
pub fn box_set[T](boxed: Box[T], value: T) -> Int  // 覆盖前先析构旧值
pub fn box_take[T](boxed: Box[T]) -> T         // 搬走：恰好一次，所有权转移给返回值
pub fn box_take_default[T](boxed: Box[T], fallback: T) -> T  // 换入新值并交回旧值
pub fn box_free[T](boxed: Box[T]) -> Int       // 析构载荷一次 + 存活块闸门
```

`box_release` 保留为 `box_free` 的同义旧名；`box_pointer` 删除（借地址已由 `box_get` 承担）。

**为什么是借用指针而不是回调 `with(f: (T) -> R)`**：（i）回调要跨包传递函数值并实例化新的泛型结果类型 `R`，跨包泛型桥今天只对「已镜像的 pub 表面」有实测证据；闭包 ABI（16B `{code, env}`）进入**泛型回调面**（泛型体复制 + 捕获闭包作实参）已有可执行例覆盖——`190_sync_array_any_all_captured_callback.ql`（内联 `any`/`all` 泛型体，捕获标量/定长数组的 `(T) -> Bool` 回调，短路以 poison + `exit` 观测）、`191_sync_option_map_chained_callback.ql`（`Option.map` 两层链式 `(T) -> U`，Some/None 两路）、`192_sync_result_map_ok_callback.ql`（`Result.map_ok` 的 Ok/Err 两路）、`193_sync_hashmap_new_callback_hooks.ql`（结构体的四个函数类型字段 + `HashMap.new` 五参回调形状），四例都 exit 42；仍缺的是**跨包**把闭包值当实参、并在新包里实例化泛型结果类型这条组合（包内 hook 目前只有命名函数的证据，`stdlib/packages/hashmap/tests/smoke.ql:551`）；（ii）`*mut T` 借用与 `std.array.Vec.get` 的既有形状一致（越界回空指针、读值由调用方 `unsafe` 读），调用点迁移是机械的；（iii）借用不引入新类型、不改 ABI，`.qi` 只是把 `-> T` 换成 `-> *T`。代价：读值必须写 `unsafe { *pointer }`，且借出的指针在 `box_set` / `box_free` 之后失效——与「拿地址」的既有语义一致。运行时验收：`packages/memory/tests/smoke.ql` 的 `box_ownership_level`（带 `Drop` 的载荷把每次析构编码成日志，并用 `block_is_owned` 断言 get/set/take/free 序列后进程仍存活）与项目例 `176_memory_box_ownership`（跨包，exit 42）。

### 3.3 `std.core`：16 → 0

```ql
// NOW：今天的样子（保留，编译无碍）
pub fn abs(value: Int) -> Int
pub fn min(left: Int, right: Int) -> Int
pub fn max(left: Int, right: Int) -> Int
pub fn clamp(value: Int, low: Int, high: Int) -> Int
pub fn sign(value: Int) -> Int
pub fn compare(left: Int, right: Int) -> Int
pub fn diff(left: Int, right: Int) -> Int
pub fn distance(value: Int, low: Int, high: Int) -> Int
pub fn div(value: Int, divisor: Int) -> Option[Int]   // 2026-12-02 实测：已落地
pub fn rem(value: Int, divisor: Int) -> Option[Int]   // 2026-12-02 实测：已落地
pub fn sum[N](values: [Int; N]) -> Int
pub fn product[N](values: [Int; N]) -> Int
pub fn average[N](values: [Int; N]) -> Int
pub fn min_of[N](values: [Int; N]) -> Int
pub fn max_of[N](values: [Int; N]) -> Int
pub fn median[N](values: [Int; N]) -> Int
```

```ql
// TARGET：0 个自由函数。前 10 个是 Int 的方法，后 6 个是数组的方法。
extend Int {
    pub fn abs(self) -> Int
    pub fn min(self, other: Int) -> Int
    pub fn max(self, other: Int) -> Int
    pub fn clamp(self, low: Int, high: Int) -> Int
    pub fn sign(self) -> Int
    pub fn compare(self, other: Int) -> Int
    pub fn diff(self, other: Int) -> Int
    pub fn distance(self, low: Int, high: Int) -> Int
    pub fn div(self, divisor: Int) -> Option[Int]     // 规则 5：除数为 0 时商不存在
    pub fn rem(self, divisor: Int) -> Option[Int]
}

extend [Int; N] {
    pub fn sum(self) -> Int
    pub fn product(self) -> Int
    pub fn average(self) -> Int
    pub fn min(self) -> Int
    pub fn max(self) -> Int
    pub fn median(self) -> Int
}
```

`extend [Int; N]` 是**改名后的**目标：`min_of` 与 `min` 在方法位置不需要两个名字（`arr.min()` 与 `value.min(other)` 由接收者区分），这正是 `_of` 后缀该消失的理由。

阻塞今天只剩一条（2026-12-02 复核）：`extend [T; N]`/`[Int; N]` 的泛型接收者生成失败（E15，`docs/design/builtin-methods.md` A.9 同）。旧版列的“`extend` 跨包不可见（E2）”**已不成立**——跨包 `use` 到即可用；`extend Int`（无泛型）跨包已可用。

### 3.4 `std.array`：25 → 12 个数组方法 + `Vec[T]` 方法

```ql
// NOW（逐包唯一可用的形态：自由函数）
pub fn len[T, N](values: [T; N]) -> Int
pub fn is_empty[T, N](values: [T; N]) -> Bool
pub fn at[T, N](values: [T; N], index: Int) -> Option[T]      // TARGET：at(i) -> Option[T]（规则 5：位置可能没东西）
pub fn first_or[T, N](values: [T; N], fallback: T) -> T       // 2026-12-02 实测：已删，`first()` 从未落地
pub fn last_or[T, N](values: [T; N], fallback: T) -> T        // 2026-12-02 实测：已删
pub fn contains[T, N](values: [T; N], needle: T) -> Bool
pub fn index_of[T, N](values: [T; N], needle: T) -> Int        // TARGET：Option[Int]，删 -1 哨兵
pub fn count[T, N](values: [T; N], matches: (T) -> Bool) -> Int
pub fn any[T, N](values: [T; N], matches: (T) -> Bool) -> Bool
pub fn all[T, N](values: [T; N], matches: (T) -> Bool) -> Bool
pub fn reverse[T, N](values: [T; N]) -> [T; N]
pub fn sort[T, N](values: [T; N], before: (T, T) -> Bool) -> [T; N]
```

```ql
// TARGET
extend [T; N] {
    pub fn len(self) -> Int
    pub fn is_empty(self) -> Bool
    pub fn at(self, index: Int) -> Option[T]
    pub fn first(self) -> Option[T]
    pub fn last(self) -> Option[T]
    pub fn contains(self, needle: T) -> Bool
    pub fn index_of(self, needle: T) -> Option[Int]      // 规则 5：位置可能不存在
    pub fn count(self, matches: (T) -> Bool) -> Int
    pub fn any(self, matches: (T) -> Bool) -> Bool
    pub fn all(self, matches: (T) -> Bool) -> Bool
    pub fn reverse(self) -> [T; N]
    pub fn sort(self, before: (T, T) -> Bool) -> [T; N]
    /// 原地版：`var self` 同包可用（E16）、跨包写回可用（E4 于 2026-12-06 证伪，见文首），跨包导出可在 S4 迁移面做。
    pub fn sort_in_place(var self, before: (T, T) -> Bool) -> Int
}
```

`first_or(…, fallback)` 与 `at(…, fallback)` 的 `_or` 形制被删：`at` 今天返回 `Option[T]` 是因为“fallback 参数分不清‘下标没中’与‘元素恰好等于 fallback’”（源码注释 `stdlib/packages/array/src/lib.ql:13-14`），而 `Option[T]` 当时被认为跨包不可用（E11，已推翻）——两个约束夹出的结果就是 `(T, Bool)`。**那个时代已经结束**：`Option[T]` 跨包可用，所以**新的约束与旧的不同**——原来是“`(T, Bool)` 的第二个位置读不出含义”，现在是“`(T, Bool)` 把不同失败压成一个 `False`”（规则 5）。`_or` 仍该删，但理由从“嵌形容得不下”换成“它把 `Option` 的两个分支合并成一个值”。**2026-12-02 实测**：`first_or`/`last_or`/`vec_at_or` 已经删掉，`index_of` 改成 `Option[Int]`——这条规则落地了，只是它最后是 `Option` 而不是 `first()`。

`Vec[T]` 保留为 **`std.array` 里的具体泛型结构 + 自由函数**（12 个 `vec_*`），直到 E14 的跨包泛型成员缺口修好；**它不进入 §3 的目标面**，也不许长出第二个容器（规则 11）。**2026-12-05 已兑现**：E14 的跨包泛型成员缺口修好之后，`Vec[T]` 改成了 `impl[T] Vec[T]` 的 10 个方法（`&self` 读、`var self` 改、`move self` 释放），11 个 `vec_*` 自由函数删除；规则 11「不许长出第二个容器」不变，`Vec` 仍然不进 §3 的目标面。

### 3.5 `std.string`：22 → 21 个方法 + 删 1 个

```ql
// NOW：全部自由函数，且因规则 10 有 4 个临时改名（见 §4 第 4 步）
// **2026-12-01 订正**：下列四个 `text_*` 临时名**从未落地**，HEAD 里就叫
// `len`/`is_empty`/`index_of`/`contains`（`string/src/lib.ql:79`/`:86`/`:178`/`:204`；**2026-12-02 实测**：这四个行号已失效，它们现在是 `extend String` 的方法，`index_of` 回 `Option[Int]`）。
// 本节把它们按“提案名（未实现）”标注，不再当作现状。
pub fn text_len(text: String) -> Int                 // **提案名（未落地）**；HEAD 是 len
pub fn text_is_empty(text: String) -> Bool            // **提案名（未落地）**；HEAD 是 is_empty
pub fn byte_at(text: String, index: Int) -> Int        // TARGET：Option[Int]，删 -1 哨兵
pub fn order(left: String, right: String) -> Int       // TARGET：left.order(right)
pub fn starts_with(text: String, prefix: String) -> Bool
pub fn ends_with(text: String, suffix: String) -> Bool
pub fn text_index_of(text: String, needle: String) -> Int     // **提案名（未落地）**；HEAD 是 index_of
pub fn text_contains(text: String, needle: String) -> Bool    // **提案名（未落地）**；HEAD 是 contains
pub fn concat(left: String, right: String) -> String   // **2026-12-07 实测**：`+` 已支持 String（M4.1 编译器内建 lowering，见 `operator-overloading.md` §2.4）；本提案保留为 `left.concat(right)` 形态，`+` 与 `concat` 同语义、互不替代
pub fn slice(text: String, start: Int, end: Int) -> String
pub fn last_index_of(text: String, needle: String) -> Int
pub fn repeat(text: String, count: Int) -> String
pub fn trim(text: String) -> String
pub fn to_upper(text: String) -> String
pub fn to_lower(text: String) -> String
pub fn join(values: *const String, count: Int, separator: String) -> String
pub fn replace(text: String, needle: String, replacement: String) -> String
pub fn split_count(text: String, separator: String) -> Int
pub fn split_into(text: String, separator: String, buffer: *mut String, capacity: Int) -> Int
// 删除：equal（`==` 已支持 String，规则 6）
// 删除：join_tail / join_two（`join` + `slice` 能表达，规则 3）
```

```ql
// TARGET
extend String {
    pub fn len(self) -> Int
    pub fn is_empty(self) -> Bool
    pub fn byte_at(self, index: Int) -> Option[Int]
    pub fn order(self, other: String) -> Int
    pub fn starts_with(self, prefix: String) -> Bool
    pub fn ends_with(self, suffix: String) -> Bool
    pub fn index_of(self, needle: String) -> Option[Int]
    pub fn contains(self, needle: String) -> Bool
    pub fn last_index_of(self, needle: String) -> Option[Int]
    pub fn concat(self, other: String) -> String
    pub fn slice(self, start: Int, end: Int) -> String
    pub fn repeat(self, count: Int) -> String
    pub fn trim(self) -> String
    pub fn to_upper(self) -> String
    pub fn to_lower(self) -> String
    pub fn replace(self, needle: String, replacement: String) -> String
    pub fn split_count(self, separator: String) -> Int
    pub fn split_into(self, separator: String, buffer: *mut String, capacity: Int) -> Int
    pub fn parse_int(self) -> Result[Int, ParseError] // 从 std.strconv 收回来（§3.7）；2026-12-02 实测：parse_int 已回 Result
    pub fn to_text(self) -> String                  // 从 std.strconv 收回来
}
```

`join` 留在 `std.array`（`extend [String; N] { join(separator) -> String }`），不在 `std.string`：主语是数组。**2026-12-04 实测：这条约束已经消掉了。**`std.string` 的 `join` 现在就是 `pub fn join[N](values: [String; N], separator: String) -> String`，依赖包导出它、消费者用 `join(values, "-")` 调用可以跑通（退出码 42，`target\lead10\probe-strjoin4`）；此前的 `*mut String + count` 形态与源码里“固定长度数组成员的公共泛型函数不能过桥”那句注释都删了。`std.array` 侧的 `extend [String; N] { join }` 仍未做。

### 3.6 `std.hashmap`

```ql
// NOW
pub fn hash_int(value: Int) -> Int
pub fn hash_string(text: String) -> Int
pub fn map_new(capacity: Int) -> MapIntInt
pub fn map_len(map: MapIntInt) -> Int
pub fn map_capacity(map: MapIntInt) -> Int
pub fn map_is_empty(map: MapIntInt) -> Bool
pub fn map_tombstones(map: MapIntInt) -> Int
pub fn map_insert(map: MapIntInt, key: Int, value: Int) -> Int
pub fn map_get(map: MapIntInt, key: Int) -> Option[Int]   // 2026-12-02 实测：fallback 已删，回 Option[Int]
pub fn map_contains(map: MapIntInt, key: Int) -> Bool
pub fn map_remove(map: MapIntInt, key: Int) -> Int
pub fn map_slot_used(map: MapIntInt, slot: Int) -> Bool
pub fn map_slot_key(map: MapIntInt, slot: Int) -> Option[Int]   // 2026-12-02 实测：fallback 已删
pub fn map_slot_value(map: MapIntInt, slot: Int) -> Option[Int]   // 2026-12-02 实测：fallback 已删
pub fn map_occupied(map: MapIntInt) -> Int
impl MapIntInt {
    pub fn free(move self) -> Int          // 今天已有（`hashmap/src/lib.ql:585-590`）；不是自由函数 `map_free`
}

// 2026-12-07 加法式新增（Stage B）：String 键的开放寻址表。键身份是字节内容，
// insert 把键字节拷进表自己的 arena；`MapIntInt` 的 15 个自由函数零改动。
impl MapStrInt {
    pub fn new(capacity: Int) -> MapStrInt
    pub fn insert(&self, key: String, value: Int) -> Result[Bool, MapError]   // Bool=是否新键
    pub fn get(&self, key: String) -> Option[Int]
    pub fn remove(&self, key: String) -> Bool
    pub fn len(&self) -> Int
    pub fn is_empty(&self) -> Bool
    pub fn free(move self) -> Int          // arena + 槽数组 + 状态块一次释放；`free(move self)` 挡住二次释放
}
```

```ql
// TARGET
pub fn hash_int(value: Int) -> Int          // 保留：(c)，没有接收者
pub fn hash_string(text: String) -> Int      // 保留：(c)

impl MapIntInt {
    pub fn new(capacity: Int) -> MapIntInt
    pub fn len(self) -> Int
    pub fn capacity(self) -> Int
    pub fn is_empty(self) -> Bool
    pub fn insert(var self, key: Int, value: Int) -> Result[Bool, MapError]   // Bool=是否新键
    pub fn get(self, key: Int) -> Option[Int]                                  // 删 fallback：规则 5
    pub fn contains(self, key: Int) -> Bool
    pub fn contains(self, key: Int) -> Bool
    pub fn remove(var self, key: Int) -> Int
    pub fn slots_used(self, slot: Int) -> Bool            // 只给调试与遍历
    pub fn slot_key(self, slot: Int, fallback: Int) -> Int
    pub fn slot_value(self, slot: Int, fallback: Int) -> Int
    /// 目标：连这个 `free` 也删掉，析构代它（规则 8）。
}
```

`MapIntInt` 三个内部数组（keys/values/tags）的所有权今天靠 `MapIntInt.free(move self)`（`hashmap/src/lib.ql:585-590`，一个 `impl` 方法而不是自由函数 `map_free`——旧版两处都误写成 `map_free`）手工归还；TARGET 里没有任何 `free`。`String` 为键的映射原先**不做**（源码头注释旧版：需要“复制键字节的所有权”或“本语言表达不出的生命周期契约”）。2026-12-07 用**不带所有权桥**的方式落地了 `MapStrInt`：`insert` 把键字节拷进表自己的 arena（调用方随即可以 `free_string` 自己的 `String`），表只由显式 `free` 释放，因此不需要语言级 String 所有权；代价是 `free` 仍必须手写，且「键随类型析构」的 `Map[String, Int]` 仍等 `impl Drop` 落地（这条与规则 8 的目标一致）。

### 3.7 `std.strconv`、`std.option`、`std.result`、`std.test`

```ql
// std.strconv NOW
pub fn format_int_radix(value: Int, radix: Int) -> String
pub fn format_int(value: Int) -> String
pub fn format_hex(value: Int) -> String
pub fn format_bool(value: Bool) -> String
pub fn parse_int_radix(text: String, radix: Int) -> Result[Int, ParseError]   // 2026-12-02 实测：TARGET 已落地
pub fn parse_int(text: String) -> Result[Int, ParseError]                      // 2026-12-02 实测：TARGET 已落地

// TARGET：整个包消失。format_* 是 Int 的方法（to_text/to_hex），parse_* 是 String 的方法。
// 包内今天的两条约束（不能用 memcmp、U64 承载 magnitude）随实现搬进 extend 块。
```

`std.strconv` 的 6 个函数在 TARGET 里 0 个留在 `std.strconv`：它没有自己的类型，全部是 `Int`→`String` 与 `String`→`Int`。**包的边界应当与“谁是主语”对齐**，而 strconv 没有主语。这也是“10 个包”在 TARGET 里应当变成 8 个的理由（**2026-12-02 实测**：今天是 **16 个包**（2026-12-06 复测），`std.strconv` 仍在，这次合并没有落地）（`strconv` 并入 `string`/`core`，`array` 的 `Vec` 与 `hashmap` 保持独立）。

```ql
// std.option NOW：10 个自由函数
pub fn is_some[T](value: Option[T]) -> Bool
pub fn is_none[T](value: Option[T]) -> Bool
pub fn unwrap_or[T](value: Option[T], fallback: T) -> T
pub fn unwrap[T](value: Option[T]) -> T
pub fn expect[T](value: Option[T], code: Int) -> T
pub fn map[T](value: Option[T], transform: (T) -> T) -> Option[T]
pub fn and_then[T](value: Option[T], transform: (T) -> Option[T]) -> Option[T]
pub fn filter[T](value: Option[T], keep: (T) -> Bool) -> Option[T]
pub fn or[T](value: Option[T], fallback: Option[T]) -> Option[T]
pub fn flatten[T](value: Option[Option[T]]) -> Option[T]

// TARGET：0 个自由函数，全部是方法
impl[T] Option[T] {
    pub fn is_some(self) -> Bool
    pub fn is_none(self) -> Bool
    pub fn unwrap_or(self, fallback: T) -> T
    pub fn unwrap(move self) -> T          // 失败是程序 bug：目标形态 trap（规则 5 的第三个出口）
    pub fn expect(move self, message: String) -> T
    pub fn map(self, transform: (T) -> T) -> Option[T]
    pub fn and_then(self, transform: (T) -> Option[T]) -> Option[T]
    pub fn filter(self, keep: (T) -> Bool) -> Option[T]
    pub fn or(self, fallback: Option[T]) -> Option[T]
    pub fn flatten(self) -> Option[T]
}
```

`expect(value, code)` 的 `code: Int` 是今天“没有 `panic`/`Never`”的替身（`std.option` 私有 `halt` 调 `extern "c" fn exit`）。TARGET 把它换成 `expect(move self, message: String)`：**失败是程序错误，不是返回值**；`exit(code)` 这条通道从公共面消失。写作时前提是 `Never`/trap 落地（当时 `docs/design/standard-library.md` §6 第 7 条实测 `-> Never` 不成立、`fn boom() -> Never { loop {} }` 还触发 borrowck 断言崩溃）。**2026-12-02 订正**：`-> Never` 已可用（`std.option` 导出 `extern "c" pub fn exit(code: Int) -> Never`），所以“没有第二个出口”这条理由只剩 `assert_*` 的返回形状还在用；`expect(move self, message: String)` 这个具体形状仍是提案。

`std.result` 同构（12 → 0），差别在 `map_ok`/`and_then_ok` 把错误类型钉死成 `Int`（源码注释 `:62-64`：泛型函数桥只带一组替换；**2026-12-02 复核**：这条理由今天不成立——`pub fn map_ok2[T, E](value: Result[T, E], transform: (T) -> T) -> Result[T, E]` 在依赖包里不标注也 exit 42，`target\docs-generic\probe\fin\f12`，所以 `E` 钉 `Int` 是选择而不是桥的限制；是否解钉不在本条改动范围）。TARGET 里错误类型随 `Result[T, E]` 的 `E` 走，这条依赖泛型桥的修复，与 E14 同源。

```ql
// std.test：唯一一个 (c) 包，6 个断言全部保留自由函数
pub fn assert_eq[T](left: T, right: T) -> Int
pub fn assert_ne[T](left: T, right: T) -> Int
pub fn assert_some[T](value: Option[T]) -> Int
pub fn assert_none[T](value: Option[T]) -> Int
pub fn assert_ok[T, E](value: Result[T, E]) -> Int
pub fn assert_err[T, E](value: Result[T, E]) -> Int
// TARGET 只改返回类型：0 通过 / 非 0 失败 → 失败即 trap，无返回值。
// 前提同 std.option.expect；**2026-12-02 实测** `Never` 已落地，这条前提不再挡人。名字不动。
```

断言返回状态码是今天“没有 `panic`”的必然结果：`std.test` 的头注释写明“测试程序把状态加起来当退出码”（`stdlib/packages/test/src/lib.ql:6-12`）。规则 5 的“失败是程序错误”在断言上最该生效，但**测试汇总协议：`main` 把各断言状态求和当退出码**（2026-12-06 订正：旧理由“没有 `Never`”已不成立——`Never` 已落地，见文首），所以断言在 TARGET 里仍返回 `Int`——**这是全库唯一保留状态码返回的公共面**，理由是它没有替代形态，不是设计偏好。

## 4. 迁移顺序

五步，每步都能独立回滚（`ql test stdlib` 绿 + `ql project emit-interface --check stdlib` 17 个 `ok interface`，E22）。顺序的判据只有一条：**先做不依赖编译器新能力的那一步**——名义类型方法化（`impl` 跨包可用，E1）今天就能做；内置类型方法化今天**也能做**（E2 订正：2026-12-02 起 `extend` 跨包 `use` 到即可用），只剩泛型接收者（E15）还要等 backend。

| 步 | 做什么 | 碰哪些文件 | 破坏什么 | 怎么保持绿 | 前置（语言侧） |
| --- | --- | --- | --- | --- | --- |
| 1 | **`std.io` 换成 `File`**：11 个自由函数 + 6 个 `File` 方法 → `File` + `open` + `close_file` + 2 个整文件糖 + 6 个路径函数 | `stdlib/packages/io/src/lib.ql`（写作时 635 行，**2026-12-02 实测 741 行**）、`stdlib/packages/io/tests/smoke.ql`（写作时 635 行，**2026-12-02 实测 823 行**，逐个入口都断言过）；`std.io` 没有其它包依赖它，starter 也不用 | 一切 `write_file`/`read_file` 的调用点；`use std.io.*` 的 11 行导入 | E8/E7 已实测这套面能跑；冒烟测试改写成 5 个函数，断言仍按 `sum_statuses` 求和 | 无。**今天可做** |
| 2 | **析构 + `defer` 方法调用**：`File` 去掉 `close_file`、`Box`/`Map` 去掉 `release`/`free` | 语言侧：`crates/ql-mir`（`CleanupKind` 加 `Drop`）、`crates/ql-codegen-llvm`（`renderer.rs:8650` 的 ICE） | 一切依赖“资源会被复制”的现有用法；`File` 复制语义（§3.1 后果 1） | 需要 `docs/design/destructors.md`（**已存在，2026-12-02 已 430 行**）先落设计 | **2026-12-02：`std.io` 这一半已落地**——`File` 是 `impl Drop` 的拥有者、`close_file` 不再是唯一关闭手段，`Box`/`Map` 那一半未动。析构包内真跑（c01 exit 7、c06 exit 9），跨包 Drop glue 已由 `60824e8c` 补上（`docs/design/destructors.md` 第 十一 节）；旧阻塞“跨包 `var self` 写回丢失”已于 2026-12-06 证伪（见文首），不再是挡路项。**2026-12-02 订正**：这里旧版写“实测 `file.view()` 会消费 owner”——那是 `8fcf263a` 之前的状态，已被 `8fcf263a` 修掉：`var self` / `self` 接收者今天按引用过桥，`file.view()` 不再关闭文件、`file.handle` 之后仍可用（实测：`var file` → `let seen = file.view()` → `seen.write` 写 10 字节 → `file.handle.is_open()` true → `file.close()` 回 0 → `seen.is_open()` false，exit 42）；写回丢失只在**跨包**路径上还成立（同包可用，见 E4/E5） **再订正（实测于 2026-12-05）**：`file.view()` / `file.handle` 已删，这一格里“`var self` / `self` 接收者按引用过桥”的结论仍然成立、而且现在是 `&self`；`&self` 方法不消耗绑定、调用点不需要 `var`。 |
| 3 | **内置类型方法化**：`std.core` 16→0、`std.array` 12、`std.string` 21、`std.option`/`std.result` 22 | 4 个 `lib.ql` + 4 个 `tests/smoke.ql` + `examples/starter/tests/smoke.ql`（`array.len`/`contains`/`reverse`/`core.sum`/`clamp` 的 5 行调用） | **5 个重名在这一步自然消失**（§1.2），所以 §4 第 4 步的临时改名可以删 | 每包一次：先加 `extend` 块、把包内调用点改成方法、再删自由函数；两个 `--check` 同时绿 | **此前列的第一条阻塞已解除**（2026-12-02：`extend` 跨包 `use` 到即可用，E2 订正），E3 只在“把方法当自由函数导入”时仍失败；剩下的阻塞是 `extend [T; N]` 里 `T`/`N` 未具体化时报 `requires concrete array length for receiver parameter type`（E15 的订正：具体化的 `extend [Int; 3]` 可用，q29 exit 6） |
| 4 | ~~**临时改名的删除**~~ **（2026-12-01 订正：本步事实上不存在）** 原计划删 `std.string` 的 `text_len`/`text_is_empty`/`text_contains`/`text_index_of` 与 `std.memory` 的 `element_at` | 无需碰任何文件 | 无 | 无 | **§4.1 的改名表从未落地**：`Select-String` 对这些 5 个名字在 `stdlib/packages/*/src/lib.ql` 里 0 命中，HEAD 一直就叫 `len`/`is_empty`/`contains`/`index_of`/`at`。本步降级为“提案（未实现）”，不要按它排期 |
| 5 | **包边界与命名空间**：`std.strconv` 并入 `std.string`/`std.core`；`std.array` 的 `join` 保持；`Vec[T]`/`MapIntInt` 冻结 | `stdlib/qlang.toml`（members）、`stdlib/qlang.lock`、`examples/starter/qlang.toml` | 所有 `use std.strconv.*` 的 6 行 | `ql project emit-interface --check stdlib` 会重排 10→9 | 第 3 步完成 |

### 4.1 第 4 步的临时改名额（精确清单）——**提案，全部未落地**

> **状态（2026-12-01 实测）**：下表整张是**提案**，未实现。`Select-String -Path stdlib\packages\*\src\lib.ql -Pattern 'text_len|text_is_empty|text_contains|text_index_of|element_at'` 在 HEAD（`61fbcbf4`）**0 命中**——`std.string` 一直叫 `len`/`is_empty`/`contains`/`index_of`（`string/src/lib.ql:79`/`:86`/`:204`/`:178`），`std.memory` 一直叫 `at`（`memory/src/lib.ql:179`）。下表“临时”列一个都不存在，所以 §4 第 4 步“删临时名”没有可删的东西。这张表**从未**被任何提交实现过。

规则 10 的代价必须一次说清，因为每多一个临时名就多一处“读者要猜”：

| 今天 | 临时 | 删掉后 |
| --- | --- | --- |
| `std.string.len` | ~~`std.string.text_len`~~ **未落地** | `text.len()` |
| `std.string.is_empty` | ~~`std.string.text_is_empty`~~ **未落地** | `text.is_empty()` |
| `std.string.contains` | ~~`std.string.text_contains`~~ **未落地** | `text.contains(pat)` |
| `std.string.index_of` | ~~`std.string.text_index_of`~~ **未落地** | `text.index_of(pat)` |
| `std.memory.at` | ~~`std.memory.element_at`~~ **未落地** | `ptr.at(i)` |

`std.array` 的四个名字**不改**：它是被更多包依赖的一侧（`std.option` 被 `std.array` 依赖，`std.array` 被 starter 依赖），改名要从依赖链下游往上游传染；`std.string` 的 4 个只在 `std.strconv`（两行 `use … as string_len`）与自己的冒烟测试里出现。

### 4.2 “绿”的定义

`ql test stdlib --link-input <libql_runtime.a>` = **23 passed; 0 failed**（2026-12-06 复测：16 个包 + starter；纯 `ql test stdlib` 20 passed / 3 failed，`std.chan`/`std.atomic`/`std.thread` 需 runtime 链接；旧值 13 passed 见后），`ql project emit-interface --check stdlib` = 17 个 `ok interface`（2026-12-06 实测；**2026-12-02 时是 13 个**，HEAD `4c350b21`，12 个包 + starter**：`ql test stdlib` = `13 passed; 0 failed`、`ql check --sync-interfaces stdlib` = 14 行 `ok:`、`ql project emit-interface --check stdlib` = 13 个 `ok interface`）。两个命令都必须每次全绿；**改名与改签名不允许跨提交**，因为冒烟测试断言的是退出码（`std.test` 的 `assert_*` 返回 0/1，`main` 把状态求和，`stdlib/packages/io/tests/smoke.ql:316-318` 的 `main` 就是 `return join_status() + path_status() + …`），一个没改的调用点会让整条测试变成一个含糊的非零值，而不是一条定位明确的错误——所以“同一提交里改 `lib.ql` 与 `tests/smoke.ql`”不是建议，是让失败可定位的前提。

## 5. 非目标

- **不做 GC**：`runtime-memory.md:68-74` 的结论沿用（FFI 成本、布局不可控、延迟不确定）。资源归还靠所有权，不靠回收器。
- **不做引用计数**：`Shared[T]`/`Rc[T]`/`Arc[T]` 是 `runtime-memory.md:42-54` 的“推荐模型”，但语言与标准库里都不存在。规则 8 的单所有权就能覆盖 `File`/`Box`/`Map` 的全部用例；引入计数等于允许“一个资源两个主人”，与“生命周期属于所有权”直接矛盾。
- **不做错误层次**：错误就是 `Result[T, E]` 里的 `E`，`E` 是一个**平锚的枚举**（§2.2）。不定义 `Error` trait、不做错误链、不做错误类型自动转换（`?` 不转换类型，所以跨包组合只能用载荷变体手搬，§2.2 第 4 条）。`?` 作为**语法糖**不属于错误层次，但它今天没有传播语义（§2.4 第 1 条）。
- **不做格式化 DSL 与字符串 DSL**：`format_int` 是“Int 变成文本”，不是 `printf`；`replace`/`split_into` 是动作，不是正则。`docs/design/influences.md` 的 `defer` 之外不引入控制流宏。
- **不做标准库里的泛型容器**（规则 11）：`Vec[T]` 是 `std.array` 里的具体实现，`MapIntInt` 是 `std.hashmap` 里的具体实现，都不长第二个实例。理由已实测：泛型方法跨包解析不到、泛型体复制进消费包后 `malloc` 未解析（E14），`extend [T; N]` 生成失败（E15），跨包公共泛型桥在「类型参数只从返回类型得到、调用点又不标注」时直接拒（`target\docs-generic\probe\pkgt2`：被测包自己的 `pub fn wrapped[T](capacity: Int) -> Vec[T]` 在 `tests/smoke.ql` 里写 `let b = wrapped(3)` → 「cannot synthesize package-under-test public function bridge for generic function」+ 点名 `wrapped`，exit 1；同一份测试写成 `let b: Vec[Int] = wrapped(3)` 则 exit 0，`probe\pkgt`；2026-12-02 实测）。旧文本引的 `join` 已不是泛型函数（`stdlib/packages/string/src/lib.ql:416 pub fn join(values: *const String, count: Int, separator: String) -> String`），不能再当例证。**在这些修好之前新增第二个容器就是新增第二个不可用的面。**
- **不改 `std.test` 的断言名字与个数**：它是 `(c)`，是唯一“已经简单”的包，动它的收益为零。
- **不做“给用户一把可配置的 API”**：`OpenMode`/`Seek` 是枚举，不是位标志字符串；不提供 `open_with(options)` 的选项结构。

## 6. 已实测证据与未验证清单

### 6.1 本文所有“已实测”对应的命令

探针目录 `<repo>/target/docs-api-probe`…`-12`（`qlang.toml` + 每个一 `src/lib.ql` 或 `src/main.ql`），重复方式：

```text
<repo>/target/debug/ql.exe project emit-interface <repo>/target/docs-api-probe4/iodemo
<repo>/target/debug/ql.exe check  <repo>/target/docs-api-probe4/app
<repo>/target/debug/ql.exe run    <repo>/target/docs-api-probe4/app
```

跨包探针需要先 `emit-interface` 被依赖的包（E1 之前的那次 `ql check` 就因为缺 `.qi` 失败过一次）。IDE 内 `ql run` 的退出码是程序的返回值，**0 = 通过**；本文用“exit 21 / 40 / 31”这类刻意构造的非零值区分“写回生效/丢失”，因为同一条断言在两种结果下都能返回 0。

### 6.2 未实测与未验证（本文不假装知道）

1. **析构、`Drop`、作用域出口自动归还**：**包内已实现（2026-12-01 订正）**。旧版写“未实现（`runtime-memory.md:60-66`，`CleanupKind` 只有 `Defer`）”，两处都已过时：`crates/ql-mir/src/scope.rs` 的 `CleanupKind` 现有 `Defer { expr }` 与 `Drop { local }` 两个变体，`impl Drop for X` 在包内真跑（`target/api-audit/c01-drop-runs` exit 7、`c06-drop-insidelib` exit 9），**设计文档**：`docs/design/destructors.md`（**430 行**；其第十节记 `std.io` 在 2026-12-02 的落地现状）给出 `impl Drop for X` + 四步落地与每条验收信号。**跨包 Drop glue 已于 2026-12-01 落地**（`60824e8c`，`target/drop-crosspkg/probe/verify` 实测），§3 的 TARGET 面里跨包析构行今天可编译。本文与它的差异：它把 `String` 记为**两段式**（2026-12-06 起）——今天可复制、不析构、由调用方手动 `free_string`（释放入口 fail-closed），P2 转成非复制 + `Drop` 并删掉 `free_string`；本文的规则 8 据此继续收窄为“除 `String` 外的资源”，待 P2 后这条豁免消失。
2. **线性类型 / “有析构的值不可隐式复制”**：未实现，但**已有设计裁决**（`docs/design/destructors.md` 第八节：`impl Drop` 的类型自动不可复制，复用现有移动诊断，不加语法）。本文 §3.1 后果 1 因此从“待决风险”降为“已知契约”；仍未实测的是它在 `File` 上的具体诊断文案。
3. **结构体字段可见性**：**已补测**（E10，`target\docs-api-probe14`）——`pub` 字段是语法错误，普通字段跨包可读写、可字面量构造，**今天没有任何封装手段**。这不是“未验证”，是已确认的缺口；它的设计归属是类型系统文档，本文只记录它对 `File` 面的影响。
4. **`impl[T] Option[T]` 的方法跨包**：只测了 `impl[T] Vec[T]`（E14：同包可用、跨包 `unknown member`）。`Option`/`Result` 的方法化是 §3.7 的 TARGET，属同一缺口，**未单独实测**。
5. **`Never`/`trap`**：`standard-library.md` §6 第 7 条实测 `-> Never` 与 `fn boom() -> Never { loop {} }` 都不可用（后者还触发 `crates/ql-borrowck/src/analyze.rs:483` 断言崩溃）。本文 §3.7 的 `unwrap(move self)`/`expect(move self, message)` 与 `assert_*` 的“失败即 trap”**未实测可用**。**2026-12-02 订正**：`-> Never` 已经可用（`std.option` 导出 `extern "c" pub fn exit(code: Int) -> Never`），所以“没有第二个出口”这条理由对 `Never` 本身已不成立，只剩 `assert_*` 的返回值形状还没换。
6. **包限定调用 `std.array.len(values)`**：写全路径时 `ql run` → `cannot lower unresolved names`（`standard-library.md` §6 第 4 条）。**2026-12-05 已实测修复形态**：`use std.array as array` 的 `array.len(values)`、`use std.core` 的 `core.max(39, 30)`、`use <dep> as <alias>` 的 `<alias>.f(...)` 在项目模式可用（`target/lead13/q13` exit 40、`target/lead13/rule10` exit 72），写全路径与单文件模式仍不可用。本文把它列为规则 10 的两条删除条件之一，这条条件**已成立**，规则 10 只剩扁平同名导入。
7. **`extend` 跨包可见性**：~~实测不可用~~ **2026-12-02 已接通并实测**——跨包 `use <pkg>.<Type>.<method>` 后方法可用（`extend String { pub fn size }` 的 `text.size()` 得 3，exit 42；去掉 `use` 报 `unknown member`；回归 `crates/ql-cli/tests/project_run_dependency_builtin_extend_methods.rs:72-76`）。这条曾是 §3 目标面里 134 个方法化导出的总闸门，现在闸门开了；仍关着的只有泛型接收者（E15）与 E3（方法当自由函数导入）。
8. ~~**`defer <方法调用>` ICE**（E6）~~ **已修（2026-12-01）**：`target/api-audit/c04-defer-method` 的 `defer file.close()` exit 0，`crates/ql-codegen-llvm/src/renderer.rs:8650` 的 `prepared bool guard lowering` 不再是阻塞。本条从“未验证”降为历史记录；今天 `defer` 的真实边界只剩 E26（参数带 `String`）。
9. ~~`std.io` 的 `File.size()` 未实测~~ **已补测**：`fseek(handle, 0, 2)` + `ftell` + 复原位置的组合在 `target\docs-api-probe4\iodemo` 里跑通，`size()` 对刚写入 5 字节的文件返回 5（E23）。**2026-12-02 实测**：`size` 今天是 `Result[Int, IoError]`，成功值是 `Ok(5)`。仍**未验证**的是大文件上 `size()` 的代价，以及非定位流（管道）上的差异——`fseek` 对不可定位流会失败，今天的设计没有处理它。（**注**：旧版此处写的 `file_size(path)` 这个函数**在 HEAD 不存在**，`Select-String 'file_size'` 0 命中，已删。）

## 7. 与其它设计文档的分工

| 文档 | 管什么 | 本文与它的关系 |
| --- | --- | --- |
| `docs/design/standard-library.md` | 每个方法的确切签名与返回类型、逐包迁移计划（写作时 5 个 Go 风格包，今天 16 个包） | 本文定“谁做成方法、叫什么、怎么报错、谁负责还”，它以“目标类型 + 名字”为键对齐；本文不重复它的签名表。**注意它 §6 里“没有 `extern "c" { … }` 块”一条已经过时**：`std.string`/`std.strconv`/`std.array`/`std.memory`/`std.io`/`std.hashmap` 今天都在用 extern 块（`std.io` 自己的注释 `:17-31`） |（已就 2026-12-01 的新规则 5 两处加了“订正”块：§3 的 `div` 与 §7 的 `-1` 层）
| `docs/design/builtin-methods.md` | `extend` 机制、`self`/`var self`/`move self` 语义、方法可见性 | 本文的规则 1/7/8 依赖它的 A.3；它 A.9 的“方法不支持重载”“可见性仅同模块内”是本文 §1.2 的两条实测来源。**它 A.3 里 “`var self` 写回仍静默丢失（task-33）”一句已部分过时**：`983c69a4`（2026-11-30）之后同包写回可用（E5），E4 已于 2026-12-06 探针证伪（跨包写回可用，见文首） |
| `docs/design/destructors.md` | `impl Drop for X`、四步落地、验收信号、`String` 的例外、`defer` 的三条实测边界、**`std.io` 的两类型落地（第十节，2026-12-02）** | 规则 8 的实现方契约；本文与它对齐后的唯一差异是本文把**标准库这一侧**的替换顺序写在 §4（它写的是编译器侧的四步），以及本文 §3.1 的 `File` 面落在它的第 4 步验收之后 |
| `docs/design/runtime-memory.md` | 值语义、所有权、`defer`、GC 结论 | 规则 7/8 的全部依据；本文 §3.1 后果 1（有析构的值不可复制）与它 `:19` “普通值按值传递”的冲突，**已由 `destructors.md` 第八节裁决**（`impl Drop` 的类型自动不可复制）；`runtime-memory.md` 的 `:36`/`:38`/`:66`/`:68` 四行（旧版记的 `:60-66`）**已于 2026-12-02 在该文里订正**：析构顺序、`CleanupKind` 两变体、`Drop` 落地与“作用域出口自动析构”都已是实现事实 |
| `docs/roadmap/current-supported-surface.md` | 已支持/未支持清单 | 它的 §stdlib 表曾写 5 个包（`core 151/16`…），**已按 2026-12-06 实测订正**：16 个包、合计 236 个 `pub fn`（154 自由 + 82 方法） |（该文的 `std.io` 行、函数名与合计曾在 2026-12-01 的同一次订正里改为当时 HEAD 的值：11 个自由函数 + 6 个方法 = 17、合计 159；**2026-12-02 又按 `c35b615c` 改为 12 + 8 = 20、合计 149**（`docs/roadmap/current-supported-surface.md` 的 `:151`/`:240` 两行）；旧表的 13 个函数名里 `append_file`/`create_file`/`file_size`/`read_all` 四个在 HEAD 不存在，见本文 §3.1）

一句话收尾：**标准库今天的复杂度不是“函数太多”，是“资源没有主人、动作没有主语”。**把动作还给类型（规则 1–3），把生命还给作用域（规则 7–9），152 个自由函数（2026-12-06 复测：126 个）与 5 个重名（今天 1 对）一起消失；这两件事各自被一个语言缺口挡住，而它们都不是“再设计一次 API”能解决的。
