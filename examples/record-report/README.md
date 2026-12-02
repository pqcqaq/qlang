# record-report —— 用标准库写的一个真实小工具

一个**纯 Qlang** 的日结账务汇总工具：读一份 ~300 行的流水账（7 个 TAB 字段），
逐行解析、分类聚合、排序，写出一份**格式固定**的汇总报告，然后再把报告**读回来
自己校验**，用退出码表达结果。

这个例子的用途有两个：

* 给标准库一个"真实程序"的验收对象 —— 只用到 `stdlib/` 里已有的公开函数，
  不碰编译器内部；
* 把"当前语言还不能做的事"记在案，供后续修编译器的人按图索骥（见
  [已知的别扭](#已知的别扭)）。

## 运行

```powershell
# 仓库根目录
.\target\debug\ql.exe check examples\record-report      # 只做检查
.\target\debug\ql.exe run   examples\record-report      # 跑，退出码 0
.\target\debug\ql.exe test  examples\record-report      # 自检，ok. 1 passed
.\target\debug\ql.exe build examples\record-report      # 出 lib.lib + lib.ll
```

`ql run` 的退出码就是工具的退出码（`main() -> Int`）。成功时写出
`examples/record-report/report.txt` 并返回 `0`；失败时**不写报告**，返回下表的码。

路径是相对的，所以 `main` 先按仓库根解析（`examples/record-report/data/journal.txt`），
读不到再按包根解析（`data/journal.txt`）—— 因此在仓库根直接跑
`target/ql/debug/lib.exe` 和在 `examples/record-report/` 里跑都能成功。
别的目录跑、又找不到输入时，返回 `10`（输入读不到），不会误报成功。

| 退出码 | 含义 |
| --- | --- |
| `0` | 成功：报告写出，并且自校验通过 |
| `10` | 输入文件读不到 |
| `11` | 输入文件是空的 |
| `12` | 输入超过 1 MiB 上限 |
| `21` | 聚合不到任何可用记录 |
| `31` | 报告写不进去 |
| `32` | 报告写短了 |
| `41` | 报告读不回来 |
| `42` | 报告的版本行不对 |
| `51`… | 报告头里的计数与内存里的统计不一致（`51` 接受数、`52` 跳过数……） |
| `61`… | 报告各段的数字与内存里的统计不一致（`61` totals、`62` stores、`63` top、`64` kinds、`65` channels、`66` rejects、`67` checksum） |

## 输入格式

`data/journal.txt`，一行一条记录，`#` 开头是注释，空行忽略：

```
seq     kind    store   sku     qty   cents   attrs
1001    sale    old-mill  AX-100  2     498     channel=web;note=promo
1002    refund  north-quay BX-010 1     -349
1003    adjust  riverside CX-007  3     -75     channel=store;note=count
```

* `seq` 正整数，**可以重复**（重复的算一条，计入 `# duplicates`，不再计入统计）；
* `kind` 是 `sale` / `refund` / `adjust`；
* `qty` 正整数；`cents` 带符号，`sale` 必须为正、`refund` 必须为负、`adjust` 任意；
* `attrs` 是 `key=value` 的 `;` 分隔表，`channel=` 那项（`web`/`store`/`partner`）
  进 `[channels]`，没有就是 `other`；
* `store` 最宽 14 字节（报告里是一列），超过的行被拒。

被拒的行不会中断程序，而是按原因归入 `[rejects]`，一共 9 类：
`too-few-fields`、`too-many-fields`、`bad-seq`、`unknown-kind`、`empty-store`、
`empty-sku`、`bad-numbers`、`bad-sign`、`long-store`。
`data/journal-crlf.txt` 是同一份数据的 CRLF 版本，自检断言两者渲染出的报告**逐字节相同**。

## 输出格式

```
# record-report 1
# accepted 216
# skipped 53
# rejected 16
# stores 8
# checksum 5b98b870
# duplicates 24
[totals]
records 216 net 275135 sales 295905 refunds -20395 adjusts -375
qty 631 pairs 291 lines 309 comments 27 blanks 26
seq first 1001 last 1335 min 1001 max 1335
[stores]
harbor-point      27    33212    35306     -2444      350      -899     6250    ...
[top]
willow-bend       48757    27
[kinds]
sale             151   295905
[channels]
web               52    83429
[rejects]
too-few-fields           1
rejected-total          16
```

列宽固定：store 名左对齐 14 列、计数 6 列右对齐、金额 9 列右对齐、序号 7 列右对齐。
**没有格式化函数**，所以这些列宽是 `Out` 缓冲区里手工拼的（`out_number_column` /
`out_text_column`）。报告末尾一定有换行，`[rejects]` 最后一行是 `rejected-total`。

**幂等**：同一份输入跑两次，`report.txt` 逐字节相同（`SHA256` 相同），自检里有一条
断言专门跑两遍比字节。

## 源码结构

`src/lib.ql` 是全部实现（约 2800 行），按段落用注释文件夹分隔：

| 段 | 内容 |
| --- | --- |
| status codes / tuning / byte constants | 退出码、容量上限、`\t` `\n` 等字节常量、三张名字表 |
| raw memory / output buffer | `Out`：一个定长字节缓冲，`out_text`/`out_decimal`/`out_hex`/`out_*_column` |
| scanning | `find_byte`、`line_end`、`trim_left/right`、`is_blank` |
| parsing | `field_text`、`parse_signed`、`parse_unsigned`、`split_fields` |
| record shape | `Record`、`parse_record`（9 种拒收原因都在这里） |
| aggregation | `StoreAgg`、`Tally`、FNV-1a checksum、`fold_record` |
| store table | `Vec[StoreAgg]` + `std.hashmap` 的名字索引，线性扫描 + 哈希提示 |
| the scan driver | `scan_lines` / `scan_one_line` |
| ordering | `sort_stores`（按净额降序，选择排序）`rank_stores`（前 N 名） |
| rendering | `render_head/totals/store_row/…/render_report` |
| reading the report back | `ReportView`、`read_report`、`absorb_*` |
| the self check | `verify_report`：把读回来的每个数字与内存里的统计逐项比对 |
| public surface | 给 `tests/smoke.ql` 的 `pub fn`（`verdict`、`line7`、`render_for`…） |
| entry point | `main` |

`tests/smoke.ql`（约 320 行）分成 11 组断言：解析、拒收、行分类、数字解析、
报告形状、可复现性、CRLF 等价、真实跑两遍的幂等、缺输入时的拒绝、读回自己的输出，
最后一组是 CRLF 等价的**诊断**版（`line_ending_difference`：一致时返回 `0`，
不一致时退出码带上第一个差异的偏移），它在正常路径上也返回 `0`，因此照常进总和。
每组返回失败个数，最后求和当退出码 —— `ql test` 只把非零当失败。

## 用到的标准库

按包分组（都是真实存在的 `pub fn`）：

* **std.string**：`len`、`byte_at`、`slice`、`index_of`、`contains`、`starts_with`、
  `ends_with`、`concat`、`trim`、`join_two`、`order`、`repeat`、
  `split_count`、`split_into`
* **std.strconv**：`format_int`、`format_hex`、`parse_int`（回 `Result[Int, ParseError]`；
  `parse_signed`/`parse_unsigned` 在它之上做了范围版）
* **std.io**：`read_file`、`write_file`、`free_string`（自检里还用到 `remove_file`）——
  前两个回 `Result[_, IoError]`，`read_file` 的 `Ok` 里 `String` 的长度就是字节数
* **std.hashmap**：类型 `MapIntInt`，`hash_string`、`map_new`、
  `map_insert`（回 `Result[Bool, MapError]`）、`map_get`（回 `Option[Int]`，不再收回退值）、
  `map_len`、`map_capacity`、`map_slot_used`、`map_slot_key`、`map_slot_value`，
  以及 `MapIntInt` 自己的 `.free()`
* **std.array**：类型 `Vec`，`vec_new`、`vec_push`、`vec_len`、`vec_free`、`vec_alloc`、
  `vec_release`（`Vec[StoreAgg]` 存门店聚合行；排序是 lib 里手写的 `sort_stores`，
  没用 `std.array.sort` —— 它要的 `before` 闭包得按指针读）
* **std.memory**：`alloc_bytes`、`release_bytes`（`Out` 的字节缓冲）
* **std.core**：`min`、`max`

`std.string` 与 `std.array` 有四个同名 `pub fn`（`len`/`is_empty`/`contains`/`index_of`），
所以直接依赖时**必须给其中一个包起别名**，否则 `ql run` 报
`found conflicting direct dependency public function imports`。

## 已知的别扭

这些是写这个例子时**真的撞到**的，没有绕改标准库；每条都能用给出的命令复现。

1. **字符串字面量没有转义**（`crates/ql-lexer/src/lexer.rs:318` 的 `lex_string`
   把内容原样保留）。`"\t"` 是反斜杠 + `t` 两个字节，不是 TAB；`"\n"` 同理。
   于是"一条用 TAB 分字段的记录"在 Qlang 里**没法用字面量写出来**。
   复现：`examples/record-report` 之外新建包，`let s: String = "\t"` 后 `len(s)` 是 2。
   本例子里的绕法：lib 里给出 `line2`…`line8`（按字段拼 TAB 的记录构造器）和
   `tab_text`/`newline_text`，自检用它们构造输入，而不是把 TAB 写进源码。

2. **`src/main.ql` 不能 import 自己包的 `src/lib.ql`**，报
   `LLVM IR backend foundation does not support imported value lowering yet`
   （`crates/ql-codegen-llvm/src/emitter.rs` 的 import 降级路径）。所以"库 + 入口"
   必须挤在一个文件里。本例子用 `[[bin]] path = "src/lib.ql"` 让同一个文件既是库又是可执行
   目标：`ql run`/`ql build` 出 `lib.exe`，`ql test` 仍能 import 它的 `pub fn`。
   复现：任一包，`src/lib.ql` 里 `pub fn helper`，`src/main.ql` 里
   `use <pkg>.helper as helper` 再调用它。

   随之而来的是：**同一文件既是 lib 又是 bin 时 `ql build --emit exe` 会报输出冲突** ——
   `build_outputs.rs` 的 `project_target_build_options` 在 `--emit` 被显式给出时不给库目标
   回退到 `StaticLibrary`，于是 lib 和 bin 两个目标都算出 `target/ql/debug/lib.exe`，
   被 `first_colliding_project_build_output_path` 拦下：
   `error: ql build resolved multiple build targets to the same output path .../lib.exe`。
   不显式给 `--emit` 就没事（默认 `llvm-ir`，库目标回退 staticlib）：
   `ql build examples/record-report` 写出 `lib.lib` + `lib.ll` + 接口文件；
   要可执行文件就用 `ql run`（它自己按 `Executable` 只建 bin 目标）。

3. **`pub const` 不跨包**。`use <pkg>.REPORT_VERSION as REPORT_VERSION` 是合法语法，
   但一旦在表达式里用到就报同一个 `imported value lowering` 错误；`[String; N]` 常量也一样。
   于是自检不能读库里的 `REPORT_VERSION`/`REJECT_COUNT`，只能自己抄一份期望值。

4. **元组只能解构，不能 `.0` 取值**。`let t = pair(); t.0` 报
   `expected `;` or end of block`。要么 `let (a, b) = pair()`，要么返回 struct。
   本例子把 `(Tally, Vec[StoreAgg], Int)` 这类三元组都包成了 `struct Run`/`struct Scan`。

5. **`and`/`or` 不存在**，布尔运算只有 `&&`/`||`。

6. **同名 `pub fn` 与私有 `fn` 不能同签名共存**：`duplicate overload of ... parameter types
   are the same; overloads must differ in parameter types or parameter count`。

7. **`Vec[T]` 不能索引**（`indexing is not supported on type Vec[StoreAgg]`），只能
   `let base: *mut StoreAgg = list.store` + `unsafe { base + i }` 走指针；
   `std.array.sort` 的 `before` 闭包也因此要按指针读。

8. **没有 `sizeof`**，`Out` 缓冲、`*mut String` 槽位、`String` 的构造全靠手写布局
   （`string_from_block` 把 `(ptr, len)` 直接写进 `String` 的两个字段）。

9. **`parse_int` 不接受前后空格**（`" 42 "` → `Result.Err(ParseError.Digit(32))`），也不接受范围 ——
   所以按"输入里的一段字节"解析时得自己写 `parse_signed`（本例子 60 行）。

10. **`ql test` 的工作目录是包根**，`ql run` 的是当前目录 —— 同一个例子两套相对路径，
    得在 README 里写清楚。

11. **构建锁是仓库级的**：`ql build/run/test` 都会锁 `stdlib/packages/*/target/ql/...`，
    别的包（甚至别的 agent）同时在构建时，本命令会等 120 秒然后
    `failed to access ... timed out waiting for ql build output lock`。看着像挂起，其实在等锁。
    并发跑测试时会偶发；重跑即可。

12. **测试进程不退出时会把 `target/ql/debug/tests/smoke.exe` 变成僵尸**，之后所有
    `ql test` 都报 `拒绝访问。 (os error 5)`。清 `examples/record-report/target/` 并结束
    残留 `smoke.exe` 才能恢复。

## 文件

```
examples/record-report/
  qlang.toml          包定义：7 个 std 依赖 + [[bin]] path = "src/lib.ql"
  src/lib.ql          全部实现 + main（~2800 行）
  tests/smoke.ql      自检，11 组断言，通过时 exit 0（~320 行）
  data/journal.txt         输入 fixture，309 行，216 条被接受、16 条被拒、24 条重复
  data/journal-crlf.txt    同一份数据的 CRLF 版，用于断言行尾不影响解析
  report.txt           **产物**，不是 fixture：`ql run` 每次重新生成
```

`report.txt` 与 `target/` 是产物，不进版本控制。
