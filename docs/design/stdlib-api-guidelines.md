# stdlib API 人因设计指南

> 目标：把 stdlib 从"函数暴露"变成"用户一眼会用"的 API。本文给出设计原则、逐包 Top 问题、before→after 草案和分阶段清单；每一项都标注它被哪个编译器机制 gate（机制定义见 `docs/design/ergonomics-mechanisms.md`）。**机制未落地的项一律标"⏸ 暂缓"，不要先加便利层。**
>
> 审计基线：main `cda4cc54`、worktree `target/apidoc/wt`（`stdlib-api-design`）。stdlib 现状统计：19 包 / 296 `pub fn` / 0 `trait` / 1 `extend`（`stdlib/packages/**/lib.ql`）。行号均在该树上复核。

## 〇、结论

stdlib 今天的问题可以归成五类，且**都能追到机制缺口**：

1. **函数暴露**：容器/可选值没有方法，`std.array.len(values)`、`std.option.unwrap_or(v, 0)`、`std.hashmap.map_get(m, k)` 全自由函数（`array/src/lib.ql:6`、`option/src/lib.ql:24`、`hashmap/src/lib.ql:503`）→ 缺 M1（数组/元组方法、泛型方法可见性）。
2. **没有统一抽象**：打印 8 个分类型入口（`out:358-403`）、错误 5 套枚举 + 手写 `code()`、无 `Iterator` → 缺 M2。
3. **默认值靠 API 变体**：`_with`/`_radix`/必填 `OpenMode`（`atomic:149`、`strconv:263`、`io:282`）→ 缺 M3（**M3 编译链已于 2026-12-07 落地**，见 `docs/design/ergonomics-mechanisms.md` §3.8；stdlib 签名归并待独立变更）。
4. **所有权手工**：12 个 `free`/`release` 入口、`String` 靠 `free_string`（`io:520`、`fs:263`）→ 缺 M6（+ ownership P2）。
5. **重叠与命名**：`fs` 与 `io` 双份文件 API（`fs:80-263` vs `io:282-520`）、`chan[T]` 全小写类型、`Option/Result` 只有自由函数 → 部分是不依赖机制就能修（阶段 0），部分是 M1/M2 的自然结果。

用现有 stdlib 写"读文件、逐行解析 Int、求和"的程序需要 **52 行**（`target/apidoc/user_view/today/`，实测可运行）；机制落地后的目标形态约 **15 行 / 12 行有效代码**（`user_view/after/main.ql` 草案；`user_view/README.md` 有逐项对照）。

## 一、设计原则（8 条）

**P1 机制先行，不为缺失机制造 API 别名。**
凡是"正确形态需要编译器多做一步"的 API（泛型打印、默认参、操作符、自动释放），在机制落地前只登记、不实现（见 §4 暂缓清单）。反例：`atomic.load_with(order)` 是默认参的替身（`atomic/src/lib.ql:149`）；`io.open(path, mode)` 强制显式 `OpenMode`（`io:282`）。

**P2 一个概念一个入口。**
同一能力只允许一个首选入口，其余标 deprecated 或删除。反例：`fs.read_file`（`fs:80`）与 `io.read_file`（`io:335`）两个同名语义、两套错误枚举；`out.print_line_int:365` / `print_line_bool:378` / `print_line_hex:393` / `print_line:403` 四个"打印一行"。

**P3 有类型就上方法；自由函数只留给泛型算法、构造、FFI 边界。**
判断法：调用方第一参数是"主角类型"时写成方法。反例：`array.len/is_empty/at/contains/index_of/count/any/all/reverse/sort` 全是自由函数（`array:6-93`），而 `Vec` 有方法（`array:170-290`）——同一包两套风格。

**P4 默认值进签名，不造 `_with`/`_radix`/`open_*` 变体。**
反例：`atomic` 的 4 组 `_with`（`atomic:149/159/169/185`）；`strconv` 的 `parse_int` vs `parse_int_radix`（`:272` vs `:263`）、`format_int` vs `format_int_radix`（`:153` vs `:119`）。M3 之后统一为 `radix: Int = 10`、`order: Int = seq_cst`——**M3 编译器机制已落地（2026-12-07）**，这些 stdlib 合并可独立排期执行。

**P5 错误是类型，不是裸 Int 码。**
所有公共失败路径返回 `Result[T, E]`，`E: Error`（M2a），`code()` 作为 `Error` 的方法保留兼容；禁止新 API 用裸 `Int` 表示错误（`hashmap.map_insert` 返回 `Result[Bool, MapError]` 是对的，`string.split_into` 返回 `Result[Int, CapacityError]` 也对）。反例：`result.map_ok` 把错误类型写死成 `Int`（`result:55`）。

**P6 所有权交给语言：Drop/RAII，不暴露手工释放。**
新 API 不返回"必须手动 free"的裸资源；`io.File` 的 `impl Drop`（`io:162`）是标准范式。M6 完成前，存量 `free` 保留但不新增；文档必须写明"何时可以省略 free"。

**P7 迭代统一：禁止把"手写 while + 下标"作为推荐写法。**
文档示例、测试、starter 中一律用 `for`；在 M2b 之前，容器遍历示例应显式标注"临时写法，Iterator 落地后简化"。反例：`user_view/today` 为逐行遍历手写了 `while offset < len` + `slice` + 手动 free（52 行程序的主体）。

**P8 命名与可发现性。**
类型名 `UpperCamel`（`chan[T]` 是例外，`chan:81`），一个包一个领域（`fs` 与 `io` 必须收敛成一个）；包内入口数量控制：能用一个 `println` 解决的不要 8 个函数；`use 包.类型` 即应带出该类型全部方法（M1）。

## 二、逐包 Top 问题与 before→after

### 2.1 I/O 层（fs / io / in / out）

**fs / io 重叠（最高优先级，阶段 0 就能收敛方向）**
- `fs.read_file:80`、`fs.write_file:122`、`fs.exists:135`、`fs.remove_file:190`、`fs.create_dir:245`、`fs.free_string:263` 与 `io.read_file:335`、`io.write_file:319`、`io.exists:362`、`io.remove_file:378`、`io.create_dir:418`、`io.free_string:520` 近乎逐条重复；错误枚举 `FsError`（`fs:46`，码 1..10）与 `IoError`（`io:88`，码 1..10）语义相同、实现各写一份 Windows FFI（`fs:34` 与 `io:129` 都是 `_wrename`）。用户必须同时 `use std.fs.*` 和 `use std.io.*` 才知道哪个是"正版"。
- 建议：**保留 `io` 作为唯一文件实现**（有 `File` 句柄 + Drop + 大文件语义，`io:33-73` 注释写明设计），`fs` 收敛为 `io` 的门面（re-export 或只留 `fs` 命名兼容别名），错误统一走 `Error` trait（M2a）。阶段 0 只做"文档标 canonical + fs 内实现委托 io"，不删 API。
- before：`use std.fs.read_file` + `use std.fs.free_string`；after：`use std.io` + `std.io.read(path)?`（或 `std.fs.read(path)` 别名），`String` 无需手动 free（M6）。
- gate：方向收敛=阶段 0；统一错误=M2a；去 free=M6。

**io**
- Top 问题：`open(path, mode)` 无默认 mode（`io:282`）；`write(contents: String)` 只收拥有所有权的 `String`、没有 `StringView` 重载（`io:206`）；`read(buffer: *mut U8, capacity: Int)` 把"分配缓冲区"甩给用户（`io:187`）；`close(move self)` / `close_file(file)` 存在但被 Drop 覆盖（`io:273`、`:312`），双入口；`free_string`（`:520`）是 `String` 无 Drop 的补丁。
- before：
  ```qlang
  use std.io.{open, OpenMode, close, free_string}
  let file: File = open(path, OpenMode.Read)?
  let closed = close(file)
  ```
  after（M3/M2a/M6 后）：
  ```qlang
  use std.io
  let file = std.io.open(path)?            // mode 默认 Read
  let text = file.read_text()?             // 内部管理缓冲
  ```
- gate：默认 mode=M3；`read_text`/`write(view)`=M1+M4（`StringView` 统一）；去 `close`/`free_string`=M6。

**out**
- Top 问题：8 个分类型打印入口（`out:358-403`）；`write/write_line` 返回 `Option[Int]`（`out:155/160`），用户被迫处理一个"几乎不可能失败"的值；`Line` 构建器（`out:436-517`）是格式化能力的唯一通道，但用户得先 `line_new` 再 `finish`。
- before：
  ```qlang
  use std.out.{print_line, print_line_int, print_hex}
  print_line("count:")
  print_line_int(count)
  print_hex(mask)
  ```
  after（M2a 后）：
  ```qlang
  use std.out.println
  println("count: {}", count)
  println("mask: {:#x}", mask)
  ```
- gate：泛型打印=M2a；`{}`/`{:#x}` 格式化=M2a（`Display` + 格式说明符，可先只做 `{}`）。

**in**
- Top 问题：只有 4 个函数（`read_byte:138`、`read_all:160`、`read_line:212`、`read_int:288`），全部返回 `Option`（丢失错误原因），且没有"提示语/循环读/按分隔符读"；无法与 `out` 组合成交互程序。
- before：`use std.in.read_line; let line = read_line()`（返回 `Option[String]`，EOF 与错误不可区分）。
- after（M2a/M2b 后）：`std.io.stdin().read_line()?`、`for line in std.io.stdin().lines()`；`Result[String, Error]`。
- gate：错误类型=M2a；`lines()`=M2b；stdin 类型化=M1/M2a。

### 2.2 容器与算法（array / hashmap / core）

**array**
- Top 问题：数组操作全是自由函数（`len:6`、`is_empty:10`、`at:16`、`contains:30`、`index_of:42`、`count:53`、`any:63`、`all:72`、`reverse:81`、`sort:93`）；`at/index_of/pop` 返回 `Option`（`array:16/42/270`），没有 `get_or` 类便捷；`Vec` 有方法但数组没有（`array:170-290`）——**同一个包两套调用风格**；`free` 手写（`:290`）。
- before：
  ```qlang
  use std.array.{len, contains, sort}
  let n: Int = len(values)
  let has: Bool = contains(values, 3)
  let ordered: [Int; 3] = sort(values, before)
  ```
  after（M1/M4/M2b 后）：
  ```qlang
  use std.array          // 数组方法随包导入
  let n = values.len()
  let has = values.contains(3)
  let ordered = values.sort_by(|a, b| a < b)   // 闭包捕获=M5
  for v in values { println(v) }               // M2b
  ```
- gate：数组方法=M1（内置复合类型 extend）；`sort_by` 捕获闭包=M5；`for`=M2b。

**hashmap**
- Top 问题：只有 `MapIntInt`（`hashmap:109`），键值都固定 Int——没有 `Map[K, V]`；操作全是自由函数（`map_insert:460`、`map_get:503`、`map_remove:530`、`map_len:240`）；`map_get` 返回 `Option[Int]`（`:503`）；`map_insert` 返回 `Result[Bool, MapError]`（`:460`）不得不用 `match`；手写 `free`（`:621`）。
- before：
  ```qlang
  use std.hashmap.{map_new, map_insert, map_get, map_len}
  let map = map_new(16)
  let inserted = map_insert(map, 1, 10)?   // Result[Bool, MapError]
  let value = map_get(map, 1)              // Option[Int]
  ```
  after（单态化+M1+M2b+M6 后）：
  ```qlang
  use std.hashmap.Map
  var map: Map[Int, Int] = Map.new()
  map[1] = 10              // M4 IndexMut
  let value = map[1]       // M4 Index（或 map.get(1) -> Option）
  for (key, value) in map { println("{} = {}", key, value) }  // M2b
  ```
- gate：泛型容器=单态化（已有）+ M1（方法）；`map[k]`=M4；迭代=M2b；去 free=M6。**这是最依赖机制组合、最不该现在加壳的包。**

**core**
- Top 问题：`abs/min/max/clamp/sign/compare/diff/distance/div/rem/sum/product/average/min_of/max_of/median` 全是自由函数（`core:5-135`），其中 `div/rem` 返回 `Option[Int]`（`core:76/83`）与语言里 `Int` 除零 `llvm.trap` 语义不一致（见 `principles.md`）；聚合函数只接 `[Int; N]`（`core:90-135`），接不了 `Vec`。
- before：`use std.core.{max, sum}; let big = max(a, b); let total = sum(values)`。
- after（M1+M2b/M4 后）：`a.max(b)`（`extend Int`）、`values.sum()`（`Iterator[Int]` 扩展）、`a / b` 仍走语言语义。
- gate：方法/M1；`sum` 泛型容器=M2b+单态化。

### 2.3 抽象与错误（option / result / strconv / string）

**option**
- Top 问题：**只有自由函数，没有方法**（`is_some:10`、`is_none:17`、`unwrap_or:24`、`unwrap:31`、`expect:38`、`map:45`、`and_then:52`、`filter:59`、`or:71`、`flatten:78`）；`unwrap_or(v, 0)` 与点号链不符直觉；`map/and_then` 接函数指针（`:45/52`），捕获闭包不可用（M5）。
- before：
  ```qlang
  use std.option.{unwrap_or, map}
  let port: Int = unwrap_or(config.port, 8080)
  let doubled = map(parse_int(text), (x: Int) => x * 2)
  ```
  after（M1/M5 后）：
  ```qlang
  use std.option.Option
  let port = config.port.unwrap_or(8080)
  let doubled = parse_int(text).map(|x| x * 2)
  ```
- gate：方法=M1；捕获闭包=M5。**std 侧不能先加方法层——M1 未完成时方法对依赖包泛型类型不可见（`Vec` 有方法、`Option` 没有方法就是这个原因的直接后果）。**

**result**
- Top 问题：同上，12 个全自由函数（`is_ok:16` … `error_to_option:98`）；`map_ok/and_then_ok` 错误类型写死 `Int`（`result:55/69`），无法配合 `IoError`/`ParseError`；`unwrap_ok_or` 等名字冗长（`:30`）。
- before：`use std.result.{unwrap_ok_or, map_ok}; let value = unwrap_ok_or(read_file(p), "default")`。
- after（M2a/M1 后）：`read_file(p).unwrap_or("default")`、`result.map(|v| ..)`、`?` 直接传播（`?` 已可用，如 `io:339`）。
- gate：方法=M1；泛型错误类型=M2a。

**strconv**
- Top 问题：`format_int_radix:119` vs `format_int:153`、`parse_int_radix:263` vs `parse_int:272`（radix 默认值缺失，M3）；**没有 `to_string` 方法**（`format_int(value)` 自由函数），没有 `Display`/`FromStr`（M2a）；`parse_int` 只接 `String` 而另有 `parse_int_view:268`，双份。
- before：`use std.strconv.{format_int, parse_int}; let text = format_int(n); let n2 = parse_int(text)?`。
- after（M2a/M3/M1 后）：`let text = n.to_string(); let n2 = text.parse_int()?;`（`Display`/`FromStr` trait）。
- gate：Trait=M2a；默认 radix=M3；`String` 方法=M1。

**string**
- Top 问题：`String` 有 40 个 extend 方法（`string:853-1044`），但 **`StringView` 另有一整套近乎同名的 16 个方法**（`string:130-186`），用户必须记住"什么时候用 view 版本"（`order`/`order_view`、`contains`/`contains_view`、`index_of`/`index_of_view`…）；`slice(start, end)` 是下标而非范围（`string:951`）；`set_byte` 存在但无 `s[i] = b` 语法（`string:870` vs M4 索引赋值缺失）；`split_into` 要求调用方给固定缓冲（`string:997`），没有 `split()` 返回迭代器；`String` 复制语义 + 手动 `free_string`（`io:520`）。
- before：
  ```qlang
  use std.string.String.split_into
  let mut buffer: [String; 8] = ["", "", "", "", "", "", "", ""]
  let parts = text.split_into(",", &mut buffer[0], 8)?
  ```
  after（M2b/M4/M6 后）：
  ```qlang
  for part in text.split(",") { println(part.trim()) }   // M2b
  let head = &text[0..3]                                  // M4 范围索引（依赖 String 所有权方案）
  ```
- gate：`split()` 迭代器=M2b；范围索引=M4+ownership；字符串统一（String/StringView 合并）与 M6/ownership 一起考虑；`String + String`=M4。

### 2.4 并发与系统（atomic / chan / sync / task / thread / time）

**atomic**
- Top 问题：4 组 `_with` 变体（`load_with:149`、`store_with:159`、`fetch_add_with:169`、`compare_exchange_with:185`）；另有 16 个 `*_raw` FFI 入口（`atomic:70-126`）与 3 个 wrapper 类型（`AtomicInt:131`、`AtomicBool:202`、`AtomicPtr:253`）并存；3 处手写 `free`（`:196/247/286`）。
- before：`use std.atomic.{AtomicInt, order_seq_cst}; let n = counter.load_with(order_seq_cst())`。
- after（M3/M6 后）：`let n = counter.load()`（默认 SeqCst）、`counter.load(order: Release)`；`AtomicInt` 自动释放。
- gate：默认参=M3；去 free=M6。

**chan**
- Top 问题：类型名 `chan[T]` 全小写（`chan:81`），与 `Vec[T]`/`Option[T]` 命名规范不一致；`send/recv/try_send/try_recv/close/free` 方法齐全但 `recv` 返回 `Option`（`:102`），没有 `for value in channel`（`:149` 附近无 Iterator）；`free` 手写（`:143`）。
- before：`var ch: chan[Int] = chan.new(4); ch.send(1); let v = ch.recv(); ch.free()`。
- after（M2b/M6 后）：`var ch: Chan[Int] = Chan.new(4)`；`for value in ch { .. }`；作用域退出自动释放。
- gate：重命名=阶段 0；Iterator=M2b；Drop=M6。

**sync**
- Top 问题：`Mutex.lock()` 后必须显式 `unlock()`（`sync:294/299`），drop 不自动解锁；4 个类型各自手写 `free`（`:199/258/304/365`）；`Once.do(action: () -> Void)`（`:343`）接无捕获回调；`WaitGroup` 无 Drop。
- before：`mutex.lock(); ...; mutex.unlock(); mutex.free()`。
- after（M6+借用/M5 后）：`let guard = mutex.lock(); ...`（guard Drop 解锁）；`once.do(|| init())`。
- gate：guard=M6+借用语义（可能需要 M2a 的泛型）；闭包=M5。

**task**
- Top 问题：`spawn_blocking(function: (*mut U8) -> Void, env: *mut U8)`（`task:48`）是"手工拆函数+环境"，正是没有捕获闭包的产物；`detach[T](task)`（`:30`）、`join_blocking(job)`（`:57`）是过程式 API；没有 `JoinHandle[T]` 类型。
- before：`use std.task.{spawn_blocking, join_blocking}; let job = spawn_blocking(work, env); let r = join_blocking(job)`。
- after（M5/M6 后）：`let handle = spawn(move || work(config))`；`handle.join()`；`JoinHandle` Drop 决定 detach。
- gate：捕获闭包=M5；typed handle/ Drop=M6+泛型。

**thread**
- Top 问题：只有 `sleep(millis)` 与 `workers()`（`thread:23/28`），`tasks.md`/`concurrency.md` 里的线程能力在 `task`/`sync` 包里分裂；`sleep_ms` 在 `time`（`time:73`）又有一份，重复。
- before：`use std.thread.sleep; sleep(100)` 与 `use std.time.sleep_ms; sleep_ms(100)` 二选一。
- after：统一到 `std.time.sleep(Duration)` 或 `std.thread.sleep`，删重复。
- gate：命名收敛=阶段 0；`Duration` 类型/操作符=M4。

**time**
- Top 问题：`wall_seconds`（`time:25`）、`monotonic_ms`（`time:34`）、`sleep_ms`（`:73`）三个裸函数，没有 `Instant`/`Duration` 类型——用户无法做"超时判断"这类常见操作；与 `thread.sleep` 重复。
- before：`use std.time.{monotonic_ms, sleep_ms}; let start = monotonic_ms(); sleep_ms(50); let elapsed = monotonic_ms() - start`。
- after（M1/M4 后）：`let start = Instant.now(); sleep(50.ms()); let elapsed = start.elapsed()`（`Instant`/`Duration` 带方法与操作符）。
- gate：duration 运算符=M4；类型方法=M1。

### 2.5 测试与内存（test / memory）

**test**
- Top 问题：6 个断言函数（`assert_eq:13`、`assert_ne:20`、`assert_some:27`、`assert_none:34`、`assert_ok:41`、`assert_err:48`），失败时无法打印"期望 vs 实际"（无 `Display`）；泛型 `assert_eq[T]` 依赖 M1/泛型桥（实测依赖包泛型函数桥接对 `T` 未绑定的调用会失败，探针 `is_err`）。
- before：`use std.test.{assert_eq}; assert_eq(value, 42)`（失败只有码，没有值文本）。
- after（M2a 后）：`assert_eq!(value, 42)` 输出 `expected 42, got 7`；`assert_ok` 等保留，错误值可 `Display`。
- gate：`Display`/诊断=M2a；宏/断言语法=阶段 0 可保持函数形态。

**memory**
- Top 问题：`alloc_bytes/alloc_zeroed_bytes/realloc_bytes/release_bytes`（`memory:52-132`）与 `alloc/alloc_zeroed/release`（`:162-179`）、`Box` 的 `box_new/box_get/box_set/box_pointer/box_release`（`:201-233`）两套接口并存；`Block`/`Box` 无 Drop（`memory:33/40`），必须手调 `release`。
- before：`use std.memory.{alloc, release}; let p = alloc[Int](16); ...; release(p)`。
- after（M1/M6 后）：`var box = Box.new(1)`；`box.get()`；`drop` 自动释放；`alloc` 仅留给 FFI 边界。
- gate：方法=M1；自动释放=M6。

## 三、分阶段重构清单（每项标 gate）

**阶段 0：不依赖机制，可立即做（1–2 周，docs + 小改）**
- [ ] `fs`/`io` 方向收敛：文档标 `io` 为唯一文件实现，`fs` 内部委托（不改导出，不删 API）。gate：无。
- [ ] 命名：`chan[T]` → `Chan[T]`（保留 `chan` 别名一版）；统一 `thread.sleep` 与 `time.sleep_ms` 的归属。gate：无。
- [ ] 文档/示例只用 canonical 入口；`std.test` 断言文档补"当前无 Display 的限制"；starter/`examples/` 中补"临时写法"标注。gate：无。
- [x] 修 `struct` 字段默认值 ICE（`renderer/mod.rs:5954`）——2026-12-07 已随 M3 落地（`M3` 实施记录见 `docs/design/ergonomics-mechanisms.md` §3.8）。

**阶段 1（gate M3：默认参/命名参）**

> 机制状态：M3 编译链已落地（parser/typeck/MIR/`.qi`/跨包桥接/struct 缺省字段，见 `docs/design/ergonomics-mechanisms.md` §3.8）。下面这些 stdlib 签名合并是**独立于编译器的 stdlib 变更**，不在 M3 机制切片里做；默认值表达式必须能由**调用方**解析（跨包时消费方需能解析该表达式里的名字），未用到的调用点不会因新增默认值而改变语义。

- [ ] `io.open(path, mode = OpenMode.Read)`；`io.seek(offset, from = SeekFrom.Start)`。
- [ ] `atomic.load()/store()/fetch_add()/compare_exchange()` 合并 `_with`（保留老名 deprecated）。
- [ ] `strconv.parse_int(text, radix = 10)`、`format_int(value, radix = 10)` 合并 `_radix` 变体。
- [ ] `hashmap.map_new(capacity = 16)`。
- [ ] `test.assert_eq` 等加可选消息参数（依赖命名参）。

**阶段 2（gate M2a：trait `Display`/`Error`）**
- [ ] `impl Display for Int/Bool/String/StringView`；`out.println("{}", value)` 单入口，旧 `print_*` 标 deprecated。
- [ ] `impl Error for IoError/FsError/ParseError/MapError/CapacityError`，`code()` 改为 trait 方法（保留自由函数兼容）。
- [ ] `result.map_ok[T, U, E]` 泛化错误类型；`?` 跨错误转换。
- [ ] `test.assert_eq` 失败输出 `Display` 文本（依赖 M2a 诊断注入）。

**阶段 3（gate M1：方法自动发现完成）**
- [ ] `Option`/`Result` 方法化（`unwrap_or/map/and_then/is_some`），自由函数保留一版。
- [ ] 数组/元组方法（`array.len/is_empty/contains/at` → `values.len()` 等）。
- [ ] `hashmap` 方法化（`map.insert/get/remove/len`）。
- [ ] `StringView` 方法与 `String` 融合（`_view` 后缀内部化，用户只见一套）。
- [ ] `use std.string as string` 模块式调用可用（编译器侧）。

**阶段 4（gate M2b：`Iterator`）**
- [ ] `Vec`/`Map`/`StringView`/`Line` 实现 `Iterator`；`for v in vec`、`for line in text.lines()`。
- [ ] `string.split()` 返回迭代器，`split_into` 降级为低层 API。
- [ ] `in.read_line` 循环写法收敛为 `stdin().lines()`；`out.Line` 作为格式化内部实现，用户用 `println("{}", ...)`。

**阶段 5（gate M4：操作符/索引）**
- [ ] `String + String`（`string:945` `concat` 作为实现）；`String` 的 `<`/`==` 走 `Ord`/`PartialEq`。
- [ ] `array`/`core` 的 `sort/median/...` 用操作符与闭包重写（依赖 M5）。
- [ ] `Vec[i]` 读/写、`Map[k]`、`s[i]`（后段，依赖 MIR place + ownership）。

**阶段 6（gate M6 + ownership）**
- [ ] `Vec`/`Map`/`Box`/`Block`/`Chan`/`Mutex`/`Semaphore`/`WaitGroup`/`Once` 全部 `impl Drop`，删 `free`/`release` 入口（保留 deprecated 一版）。
- [ ] `String` 转非复制 + Drop，删 `free_string`（`io:520`、`fs:263`）；`io.File` 已是范式。
- [ ] `memory` 的 `Box` 方法化 + 自动释放；`alloc/release` 只留 FFI 边界。
- [ ] `Mutex.lock()` 返回 guard（依赖借用语义，单独评估）。

**阶段 7（gate M5：捕获闭包）**
- [ ] `array.any/all/sort` 接受捕获闭包；`option.map/and_then`、`result.map_ok` 同上。
- [ ] `task.spawn(move || ..)` + `JoinHandle`；`sync.Once.do(|| ..)`。
- [ ] 文档示例用闭包替换"顶层函数 + env 指针"写法。

## 四、暂缓清单（机制未落地前禁止新增的 std API）

| 暂缓项 | 为什么 | 解锁条件 |
| --- | --- | --- |
| `out.println[T]` / 泛型 `Display` 层 / `to_display` | 没有 trait 就只能是分类型函数，加一层也是错形态 | M2a |
| `Option`/`Result`/数组/`Map` 的方法层 | M1 未完成时方法可见性不稳定（数组无方法、泛型依赖方法镜像不完整） | M1 |
| `String + String` / `+=` / 范围索引糖 | M4 与 String 所有权未定，方向可能返工 | M4 + ownership |
| `Map[K, V]`/`Set` 泛型容器 | 需要单态化 + M1 + M2b + M6 组合，现在只会复制桥接坑 | M1+M2b+M6 |
| `open_read`/`open_write`/更多 `_with` 别名 | M3 落地后全部由默认参替代 | M3（反向：M3 后删除） |
| 新 `free`/`release`/`close` 入口或 `defer` 封装 | M6 的目标是删除手工释放 | M6 |
| `MutexGuard` 结构体模拟 | 需要借用/生命周期语义，当前 `&self` 做不出正确 guard | M6 + 借用 |
| 闭包出现在 `.qi` 签名（跨包回调） | M5 未完成，接口格式会返工 | M5 |
| `fs` 新增函数 | 先收敛 `fs`/`io`，别在重复实现上加东西 | 阶段 0 决策 |

## 五、验收与兼容策略

- **兼容**：所有阶段都遵循"新增 canonical、旧入口标 deprecated、一个发布周期后删"；不直接删除公共符号（`io.close`/`free_string` 等保留到 M6 后一版）。
- **回归门槛**：每个阶段必须过 `ql check`（examples + starter）、`ql run` 冒烟（`target/apidoc/user_view/today` 迁移版）、`ql test stdlib`（当前 24 项）、以及 `docs/design/*` 里对应的机制回归矩阵（见 `ergonomics-mechanisms.md` §各机制 6）。
- **文档同步**：`docs/stdlib-api.md`、`docs/standard-library.md`、`docs/current-supported-surface.md` 里的 API 表要随阶段更新；`docs/design/stdlib-api-guidelines.md`（本文）是排期依据，不是用户手册。
- **度量**：以 `user_view/today` 的 52 行（49 行有效代码）程序为基线，每阶段记录它能缩到多少行（目标 ≤15 行 / 有效代码 ≤12 行）；这是"人因是否真的改善"的唯一硬指标。

## 六、证据与相关文档

- 逐包行号来自当前树 `stdlib/packages/<pkg>/src/lib.ql`，已用 grep 复核；调用风格问题（数组 vs Vec）见 `array:6-93` 与 `array:170-290` 的对照。
- 机制细节与实测矩阵：`docs/design/ergonomics-mechanisms.md`（含 27 个探针的结果表）。
- 用户视角程序：`target/apidoc/user_view/today/src/main.ql`（52 行，实测 exit 0、输出 `lines: 3 / sum: 42`），目标形态草案 `target/apidoc/user_view/after/main.ql`。
- 既有设计：`docs/design/type-system.md`（trait 现状）、`destructors.md`（Drop）、`ownership.md`（String P2）、`stdlib-error-contract.md`（错误码）、`stdlib-api.md`（现行 API 准则，本文修订其优先级）。
- 本文不修改 `docs/plans/index.md`。
